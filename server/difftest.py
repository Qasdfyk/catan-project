"""
Differential test: the Rust rules (server/rules) against game.py.

Both run in one Python process, the Rust ones through the catan_rules module
(server/rules-py). After every action the test compares the saved state, the
recorded events, both views of every seat and, for refused actions, the
message. The first difference stops the run and prints where it is.

Four parts:
  ports     the 9 port slots along the coast
  records   saved games (backend/records and any --records directories)
            replayed event by event in both
  random    random games: game.py's random player, plus "probes", random
            actions with random arguments, most of them illegal or malformed,
            which both must refuse with the same message; some steps time out
            (auto_finish_turn), and every other game fills a hand so the bank
            runs short
  json      after every step, the Rust rules load Python's state and must
            write back the same state

Build the module first (scripts/pymodule.sh), then from the repository root:
  backend/.venv/bin/python server/difftest.py --games 50
"""
import argparse
import copy
import glob
import gzip
import json
import os
import random
import sys
import time

SERVER = os.path.dirname(os.path.abspath(__file__))
BACKEND = os.path.join(os.path.dirname(SERVER), "backend")
sys.path[:0] = [BACKEND, os.environ.get("CATAN_RULES_PY", os.path.join(SERVER, "target", "py"))]

import catan_rules  # noqa: E402
from app.models.board import Board, ResourceType  # noqa: E402
from app.models.game import GameState, TurnPhase  # noqa: E402
from app.models.recording import corner_json  # noqa: E402
from app.models.settings import GameSettings  # noqa: E402
from app.services import game_record  # noqa: E402
from app.services.actions import apply_action  # noqa: E402
from app.services.random_player import play_step  # noqa: E402
from app.services.serializer import GameSerializer  # noqa: E402
from app.services.views import private_view, public_view  # noqa: E402

RESOURCES = ["wood", "brick", "sheep", "wheat", "ore"]
ACTIONS = [
    "build_settlement", "build_road", "upgrade_city", "roll_dice", "discard", "move_robber",
    "trade_with_bank", "offer_trade", "respond_trade", "confirm_trade", "cancel_trade",
    "buy_dev_card", "play_knight", "play_road_building", "play_year_of_plenty", "play_monopoly",
    "end_turn", "steal", "fly",
]


class Difference(Exception):
    pass


def first_difference(a, b, path="$"):
    """The path of the first place where two JSON values differ, or None."""
    if isinstance(a, dict) and isinstance(b, dict):
        for key in sorted(set(a) | set(b)):
            if key not in a or key not in b:
                return f"{path}.{key} (missing in {'rust' if key in a else 'python'})"
            found = first_difference(a[key], b[key], f"{path}.{key}")
            if found:
                return found
        return None
    if isinstance(a, list) and isinstance(b, list):
        if len(a) != len(b):
            return f"{path} (length {len(a)} vs {len(b)}): {a} vs {b}"
        for i, (x, y) in enumerate(zip(a, b, strict=True)):
            found = first_difference(x, y, f"{path}[{i}]")
            if found:
                return found
        return None
    if a != b or type(a) is not type(b):
        return f"{path}: python {a!r} vs rust {b!r}"
    return None


def plain(value):
    """Enums and other str subclasses become plain JSON."""
    return json.loads(json.dumps(value))


def comparable_state(state):
    """
    Player ids are random, and game.py keeps a resource key once it has seen
    it (a Counter), so an empty one may or may not be there. Neither is a rule.
    """
    state = copy.deepcopy(state)
    for player in state["players"]:
        del player["id"]
        player["resources"] = {r: player["resources"].get(r, 0) for r in RESOURCES}
    return state


def by_position(items):
    """game.py lists legal corners from a set, so its order is the hash order."""
    return sorted(items, key=lambda c: json.dumps(c, sort_keys=True))


def python_views(game):
    room = {
        "room_id": "difftest", "version": 0, "status": "playing", "host_seat": 0,
        "seats": [{"name": p.name} for p in game.players],
    }
    view = plain(public_view(room, game))
    for player in view["players"]:
        del player["is_bot"], player["bot_level"]
    private = [plain(private_view(game, seat)) for seat in range(len(game.players))]
    return {"players": view["players"], "game": view["game"]}, private


def normalize_private(view):
    for key in ("settlements", "roads"):
        view["legal"][key] = by_position(view["legal"][key])
    return view


class Pair:
    """A game in both implementations, kept in step and compared."""

    def __init__(self, game, views=True):
        self.py = game
        self.rs = catan_rules.Game.from_json(json.dumps(GameSerializer.game_to_dict(game)))
        self.views = views
        self.steps = 0
        self.compare("start")

    def compare(self, where):
        self.steps += 1
        state = plain(GameSerializer.game_to_dict(self.py))
        found = first_difference(comparable_state(state), comparable_state(json.loads(self.rs.to_json())))
        if found:
            raise Difference(f"{where}: state {found}")
        # Loading Python's state and writing it back must not change it
        reloaded = json.loads(catan_rules.Game.from_json(json.dumps(state)).to_json())
        found = first_difference(comparable_state(state), comparable_state(reloaded))
        if found:
            raise Difference(f"{where}: reloaded state {found}")
        if self.views:
            public, private = python_views(self.py)
            found = first_difference(public, json.loads(self.rs.public_view()))
            if found:
                raise Difference(f"{where}: public view {found}")
            for seat, view in enumerate(private):
                found = first_difference(normalize_private(view), normalize_private(json.loads(self.rs.private_view(seat))))
                if found:
                    raise Difference(f"{where}: private view of seat {seat} {found}")

    def compare_events(self, where, events):
        found = first_difference(events, json.loads(self.rs.take_events()))
        if found:
            raise Difference(f"{where}: events {found}")

    def replay_events(self, events, where):
        """Feeds actions Python already took to the Rust rules, with Python's luck."""
        for event in events:
            outcome = event.get("outcome", {})
            steals = [outcome["resource"]] if event["action"] == "steal" else []
            try:
                self.rs.apply(event["seat"], event["action"], json.dumps(event["payload"]), outcome.get("dice", []), steals)
            except ValueError as error:
                raise Difference(f"{where}: rust refused {event['action']} that python took: {error}") from None
        self.compare_events(where, events)

    def act(self, seat, action, payload, where, chance=None):
        """A client's action in both; both must take it or refuse it with the same message."""
        if chance is not None:
            self.py.rng = chance
        try:
            apply_action(self.py, seat, action, payload)
            py_error = None
        except ValueError as error:
            py_error = str(error)
        finally:
            self.py.rng = random
        events = plain(self.py.take_events())
        dice = [d for e in events for d in e.get("outcome", {}).get("dice", [])]
        steals = [e["outcome"]["resource"] for e in events if e["action"] == "steal"]
        try:
            self.rs.apply(seat, action, json.dumps(payload), dice, steals)
            rs_error = None
        except ValueError as error:
            rs_error = str(error)
        if py_error != rs_error:
            raise Difference(f"{where}: {action} {payload} from seat {seat}: python {py_error!r} vs rust {rs_error!r}")
        self.compare_events(where, events)
        self.compare(where)
        return py_error is None

    def time_out(self, rng, where):
        try:
            self.py.auto_finish_turn(rng)
        except ValueError as error:
            raise Difference(f"{where}: python could not finish the turn: {error}") from None
        events = plain(self.py.take_events())
        choices, dice, steals = [], [], []
        for event in events:
            payload, outcome = event["payload"], event.get("outcome", {})
            kind = {"build_settlement": "settlement", "build_road": "road"}.get(event["action"])
            if kind:
                choices.append({"kind": kind, "value": payload})
            elif event["action"] == "move_robber":
                choices.append({"kind": "robber", "value": payload["hex"]})
            elif event["action"] == "steal":
                choices.append({"kind": "victim", "value": payload["victim_seat"]})
                steals.append(outcome["resource"])
            elif event["action"] == "discard":
                choices.append({"kind": "discard", "value": payload["cards"]})
            dice += outcome.get("dice", [])
        try:
            self.rs.auto_finish_turn(json.dumps(choices), dice, steals)
        except ValueError as error:
            raise Difference(f"{where}: rust could not finish the turn with python's choices: {error}") from None
        self.compare_events(where, events)
        self.compare(where)


def check_ports():
    board = Board.create_standard_game()
    coast = Board._coastal_edges_in_order(board)
    slots, index = [], 0
    for i in range(9):
        slots.append([corner_json(v) for v in coast[index].get_vertices()])
        index += 4 if i % 3 == 2 else 3
    found = first_difference(slots, json.loads(catan_rules.port_slots()))
    if found:
        raise Difference(f"port slots: {found}")
    print("ports: 9 slots, no differences")


def load(path):
    opener = gzip.open if path.endswith(".gz") else open
    with opener(path, "rt", encoding="utf-8") as file:
        return json.load(file)


def check_records(paths, views):
    events = 0
    for path in paths:
        record = load(path)
        pair = Pair(game_record._start(record), views)
        for index, event in enumerate(record["events"]):
            chance = game_record._RecordedChance(index, event.get("outcome", {}))
            where = f"{os.path.basename(path)} event {index}"
            if not pair.act(event["seat"], event["action"], event["payload"], where, chance):
                raise Difference(f"{where}: both refused a recorded action")
        events += len(record["events"])
    print(f"records: {len(paths)} games, {events} events, no differences")


def random_cube(rng, radius=3):
    while True:
        q, r = rng.randint(-radius, radius), rng.randint(-radius, radius)
        if abs(q + r) <= radius:
            return {"q": q, "r": r, "s": -q - r}


def random_cards(rng):
    names = RESOURCES + ["desert"]
    return {rng.choice(names): rng.choice([-1, 0, 1, 1, 2, 3, 4]) for _ in range(rng.randint(0, 3))}


JUNK = [None, True, 1.0, "x", [], {}, -1, 7, 10**30, {"q": 0, "r": 0}, {"q": 1, "r": 1, "s": 1}, {"q": True, "r": 0, "s": 0}]


def random_probe(game, rng):
    """
    A random action with random arguments, most of them illegal. Half the
    arguments are aimed near the legal ones (the robber's hex, a corner with a
    building, the seat that has to discard), because a purely random corner
    rarely reaches the checks that matter. A few are malformed on purpose.
    """
    n = len(game.players)
    seat = game.current_turn_index if rng.random() < 0.7 else rng.randrange(n)
    action = rng.choice(ACTIONS)
    aimed = rng.random() < 0.5
    if game.turn_phase == TurnPhase.DISCARD and game.pending_discards and rng.random() < 0.5:
        # The phase lasts one action per player, so probes aim at it while it lasts
        action, aimed = "discard", True
        color = rng.choice(list(game.pending_discards))
        seat = next(i for i, p in enumerate(game.players) if p.color == color)
    if game.trade_offer is not None and rng.random() < 0.5:
        action = "respond_trade"
        seat = rng.choice([i for i, p in enumerate(game.players) if p.color != game.trade_offer.proposer])

    position = {"hex": random_cube(rng), "direction": rng.randrange(6)}
    if aimed and game.settlements and action in ("build_settlement", "upgrade_city", "build_road"):
        v = rng.choice(list(game.settlements))
        position = {"hex": {"q": v.owner.q, "r": v.owner.r, "s": v.owner.s}, "direction": rng.choice([v.direction, rng.randrange(6)])}
    robber_hex = random_cube(rng)
    if aimed and game.robber_hex is not None:
        h = game.robber_hex
        robber_hex = {"q": h.q, "r": h.r, "s": h.s}
    cards = random_cards(rng)
    if aimed and action == "discard":
        hand = [r for r, k in game.players[seat].resources.items() for _ in range(k)]
        want = game.pending_discards.get(game.players[seat].color, 0) + rng.choice([-1, 0, 0, 1])
        picked = rng.sample(hand, max(0, min(want, len(hand))))
        cards = {r.value: picked.count(r) for r in set(picked)}
        if cards and rng.random() < 0.3:
            # The right total with a negative entry: only the sign check can refuse it
            cards[rng.choice(list(cards))] += 1
            cards[rng.choice([r for r in RESOURCES if r not in cards] or RESOURCES)] = -1
    resource = rng.choice(RESOURCES + ["desert"])
    payload = {
        "build_settlement": position,
        "build_road": position,
        "upgrade_city": position,
        "discard": {"cards": cards},
        "move_robber": {"hex": robber_hex},
        "trade_with_bank": {"give": resource, "get": rng.choice(RESOURCES)},
        "offer_trade": {"give": random_cards(rng), "get": random_cards(rng)},
        "respond_trade": {"accept": rng.choice([True, True, True, False, False, 1, "yes", None])},
        "confirm_trade": {"partner_seat": rng.randrange(n + 1)},
        "play_year_of_plenty": {"first": resource, "second": rng.choice(RESOURCES)},
        "play_monopoly": {"resource": resource},
        "steal": {"victim_seat": rng.randrange(n + 1)},
    }.get(action, {})
    if payload and rng.random() < 0.1:
        # One argument replaced by something no client should send
        key = rng.choice(list(payload))
        payload = dict(payload, **{key: rng.choice(JUNK)})
        if key == "hex" and rng.random() < 0.5:
            payload = dict(position, direction=rng.choice(JUNK))
    return seat, action, payload


def open_offer(pair, rng, where):
    """
    Leaves a trade offer open. The random player confirms its trades at once,
    so without this, answers to an offer (accepted, declined, odd values) would
    almost never meet one.
    """
    game = pair.py
    player = game.get_current_player()
    mine = [r.value for r in ResourceType if r != ResourceType.DESERT and player.resources[r] > 0]
    if game.turn_phase != TurnPhase.MAIN_PHASE or game.is_game_over or not mine:
        return False
    give = rng.choice(mine)
    get = rng.choice([r for r in RESOURCES if r != give])
    return pair.act(game.current_turn_index, "offer_trade", {"give": {give: 1}, "get": {get: 1}}, where)


def squeeze_bank(pair, rng):
    """
    Hands one player a pile of one resource so the bank runs short: random
    play almost never does, and the short-bank rule needs it.
    """
    seat = rng.randrange(len(pair.py.players))
    player = pair.py.players[seat]
    resource = ResourceType(rng.choice(RESOURCES))
    held_by_others = sum(p.resources[resource] for p in pair.py.players if p is not player)
    # Leave 1 to 3 cards in the bank: with 0 left, "nobody gets any" and "everyone gets what is left" look alike
    player.resources[resource] = max(0, 19 - held_by_others - rng.randint(1, 3))
    pair.rs.set_resources(seat, [player.resources[ResourceType(r)] for r in RESOURCES])


def check_random(games, seed, probe_rate, timeout_rate, max_steps, views):
    steps = probes = accepted = timeouts = 0
    for g in range(games):
        game_seed = seed + g
        rng = random.Random(game_seed)
        random.seed(game_seed)  # the board and the deck come from the global generator
        players = rng.choice([2, 3, 4, 4])
        settings = GameSettings(
            victory_points=rng.choice([10, 10, 8]),
            discard_limit=rng.choice([7, 7, 9]),
            desert=rng.choice(["random", "center"]),
            friendly_robber=rng.random() < 0.5,
        )
        game = GameState.create_new_game(["Alice", "Bob", "Charlie", "Dana"][:players], settings, first_seat=rng.randrange(players))
        pair = Pair(game, views)
        for step in range(max_steps):
            if pair.py.is_game_over:
                break
            where = f"game {game_seed} step {step}"
            if g % 2 and step % 200 == 100:
                squeeze_bank(pair, rng)
                pair.compare(where + " (squeezed)")
            roll = rng.random()
            if roll < probe_rate:
                probes += 1
                accepted += pair.act(*random_probe(pair.py, rng), where + " (probe)")
            elif roll < probe_rate + 0.03 and open_offer(pair, rng, where + " (open offer)"):
                pass
            elif roll < probe_rate + 0.03 + timeout_rate:
                timeouts += 1
                pair.time_out(rng, where + " (time out)")
            else:
                play_step(pair.py, rng)
                pair.replay_events(plain(pair.py.take_events()), where)
                pair.compare(where)
            steps += 1
        # A finished game refuses everything the same way
        for _ in range(20):
            probes += 1
            accepted += pair.act(*random_probe(pair.py, rng), f"game {game_seed} after the end")
    print(f"random: {games} games, {steps} steps, {probes} probes ({accepted} accepted), {timeouts} time-outs, no differences")


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--games", type=int, default=30, help="random games to play")
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--probe-rate", type=float, default=0.3, help="share of steps that are random probes")
    parser.add_argument("--timeout-rate", type=float, default=0.03, help="share of steps where the turn times out")
    parser.add_argument("--max-steps", type=int, default=6000)
    parser.add_argument("--records", action="append", default=[], help="a directory of game records, may repeat")
    parser.add_argument("--max-records", type=int, default=None, help="at most this many records")
    parser.add_argument("--no-views", action="store_true", help="skip the views, which are the slow part")
    args = parser.parse_args(argv)

    started = time.time()
    try:
        check_ports()
        paths = []
        for directory in [os.path.join(BACKEND, "records"), *args.records]:
            paths += sorted(glob.glob(os.path.join(directory, "*.json.gz")) + glob.glob(os.path.join(directory, "*.json")))
        check_records(paths[: args.max_records], not args.no_views)
        check_random(args.games, args.seed, args.probe_rate, args.timeout_rate, args.max_steps, not args.no_views)
    except Difference as difference:
        print(f"DIFFERENCE {difference}")
        return 1
    print(f"no differences in {time.time() - started:.0f} s")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
