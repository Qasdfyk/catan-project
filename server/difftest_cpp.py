"""
Differential test: the Rust rules (server/rules) against the C++ rules of
catan-analysis-engine.

difftest.py checks Rust against game.py, but game.py costs milliseconds per
action, so it covers dozens of games. Rust and C++ both take microseconds, so
this test plays the games inside Rust (a seeded random player, the same one as
random_player.py) and only compares here: after every step the whole state in
the engine's form, the legal moves of the seat to move, and every eighth step
those of every seat. Random "probes", actions with random arguments that are
mostly illegal, must be refused by both. The games run in parallel processes.

Build both modules first:
  server/scripts/pymodule.sh
  (cd ../catan-analysis-engine && cmake --preset python && cmake --build --preset python)
then from the repository root:
  backend/.venv/bin/python server/difftest_cpp.py --games 2000 --workers 8
"""
import argparse
import json
import multiprocessing
import os
import random
import sys
import time

SERVER = os.path.dirname(os.path.abspath(__file__))
ENGINE = os.environ.get("CATAN_ENGINE", os.path.join(SERVER, "..", "..", "catan-analysis-engine"))
sys.path[:0] = [
    os.environ.get("CATAN_RULES_PY", os.path.join(SERVER, "target", "py")),
    os.environ.get("CAE_PY", os.path.join(ENGINE, "build", "python", "python")),
]

import cae_py  # noqa: E402
import catan_rules  # noqa: E402

RESOURCES = ["wood", "brick", "sheep", "wheat", "ore"]
ACTIONS = [
    "build_settlement", "build_road", "upgrade_city", "roll_dice", "discard", "move_robber",
    "trade_with_bank", "offer_trade", "respond_trade", "confirm_trade", "cancel_trade",
    "buy_dev_card", "play_knight", "play_road_building", "play_year_of_plenty", "play_monopoly",
    "end_turn", "steal",
]


class Difference(Exception):
    pass


def first_difference(a, b, path="$"):
    """The path of the first place where two JSON-like values differ, or None."""
    if isinstance(a, dict) and isinstance(b, dict):
        for key in sorted(set(a) | set(b)):
            if key not in a or key not in b:
                return f"{path}.{key} (missing on one side)"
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
        return f"{path}: rust {a!r} vs c++ {b!r}"
    return None


def same(rust_json, cpp_json, what):
    rust, cpp = json.loads(rust_json), json.loads(cpp_json)
    if rust != cpp:
        raise Difference(f"{what} differs at {first_difference(rust, cpp)}")


_indices_set = False


def set_indices():
    """Tells the Rust module the engine's number of every corner, side and hex,
    after checking that both boards have the same shape. Once per process: a
    forked worker inherits them."""
    global _indices_set
    if _indices_set:
        return
    topology = json.loads(catan_rules.topology())
    nodes = [cae_py.node_at(q, r, d) for q, r, d in topology["nodes"]]
    edges = [cae_py.edge_at(q, r, d) for q, r, d in topology["edges"]]
    hexes = [(q, r, cae_py.hex_at(q, r)) for q, r in topology["hexes"]]
    if sorted(nodes) != list(range(54)) or sorted(edges) != list(range(72)) or sorted(h for _, _, h in hexes) != list(range(19)):
        raise Difference("topology: the corners, sides or hexes do not map one to one")
    catan_rules.set_engine_indices(nodes, edges, hexes)
    _indices_set = True


def random_cube(rng, radius=3):
    while True:
        q, r = rng.randint(-radius, radius), rng.randint(-radius, radius)
        if abs(q + r) <= radius:
            return {"q": q, "r": r, "s": -q - r}


def random_cards(rng):
    names = RESOURCES + ["desert"]
    return {rng.choice(names): rng.choice([-1, 0, 1, 1, 2, 3, 4]) for _ in range(rng.randint(0, 3))}


def random_probe(info, rng):
    """A random action with random arguments, most of them illegal; half of
    them aimed near legal ones, as in catan-analysis-engine's difftest."""
    n = info["players"]
    seat = info["current"] if rng.random() < 0.7 else rng.randrange(n)
    if info["phase"] == "discard" and info["pending"] and rng.random() < 0.5:
        seat = rng.choice(info["pending"])[0]
    action = rng.choice(ACTIONS)
    aimed = rng.random() < 0.5

    position = {"hex": random_cube(rng), "direction": rng.randrange(6)}
    if aimed and info["buildings"] and action in ("build_settlement", "upgrade_city", "build_road"):
        position = rng.choice(info["buildings"])
    robber_hex = info["robber"] if aimed and info["robber"] else random_cube(rng)
    cards = random_cards(rng)
    if aimed and action == "discard":
        hand = [RESOURCES[r] for r, k in enumerate(info["resources"][seat]) for _ in range(k)]
        owed = dict(info["pending"]).get(seat, 0)
        picked = rng.sample(hand, max(0, min(owed + rng.choice([-1, 0, 0, 1]), len(hand))))
        cards = {r: picked.count(r) for r in set(picked)}
    resource = rng.choice(RESOURCES + ["desert"])
    payload = {
        "build_settlement": position,
        "build_road": position,
        "upgrade_city": position,
        "discard": {"cards": cards},
        "move_robber": {"hex": robber_hex},
        "trade_with_bank": {"give": resource, "get": rng.choice(RESOURCES)},
        "offer_trade": {"give": random_cards(rng), "get": random_cards(rng)},
        "respond_trade": {"accept": rng.random() < 0.6},
        "confirm_trade": {"partner_seat": rng.randrange(n + 1)},
        "play_year_of_plenty": {"first": resource, "second": rng.choice(RESOURCES)},
        "play_monopoly": {"resource": resource},
        "steal": {"victim_seat": rng.randrange(n + 1)},
    }.get(action, {})
    return seat, action, payload


def cpp_refuses(engine, seat, action, payload, where):
    """A refused action records no outcome; the engine needs one to roll, and
    refuses a steal it would allow with "bad_outcome", which here means it disagrees."""
    event = {"seat": seat, "action": action, "payload": payload}
    if action == "roll_dice":
        event["outcome"] = {"dice": [3, 4]}
    if engine.apply(json.dumps(event)) in ("", "bad_outcome"):
        raise Difference(f"{where}: rust refused {event}, c++ would accept it")


def squeeze_bank(game, engine, rng):
    """Leaves 1 to 3 cards of one resource in the bank, in both alike, so the
    rule for a short bank gets played (random play almost never empties it).
    Only before or after the roll: a hand changed while a steal or a discard
    waits could leave no victim, or a debt larger than the hand, which no real
    game reaches."""
    info = json.loads(game.probe_info())
    if info["phase"] not in ("roll_dice", "main_phase"):
        return
    hands = info["resources"]
    seat, slot = rng.randrange(len(hands)), rng.randrange(5)
    held_by_others = sum(hand[slot] for s, hand in enumerate(hands) if s != seat)
    hand = list(hands[seat])
    hand[slot] = max(0, 19 - held_by_others - rng.randint(1, 3))
    game.set_resources(seat, hand)
    engine.set_hand(seat, hand)


def play(job):
    """Plays the games of one worker; returns counts, or the first difference."""
    first, games, probe_rate, max_steps = job
    set_indices()
    steps = probes = accepted = finished = 0
    for g in range(first, first + games):
        rng = random.Random(g)
        players = rng.choice([2, 3, 4, 4])
        settings = {
            "victory_points": rng.choice([10, 10, 8]),
            "discard_limit": rng.choice([7, 7, 9]),
            "friendly_robber": rng.random() < 0.5,
        }
        game = catan_rules.Game.create(["A", "B", "C", "D"][:players], json.dumps(settings), rng.randrange(players), g)
        engine = cae_py.Engine(game.record_header())
        where = f"game {g}"
        squeeze = g % 2 == 1
        try:
            same(game.engine_snapshot(), engine.snapshot(), f"{where} start: state")
            for step in range(max_steps):
                info = None
                if squeeze and step > 4 * players and rng.random() < 0.05:
                    squeeze_bank(game, engine, rng)
                if rng.random() < probe_rate:
                    info = json.loads(game.probe_info())
                    if info["game_over"]:
                        break
                    seat, action, payload = random_probe(info, rng)
                    probes += 1
                    try:
                        game.apply_random(seat, action, json.dumps(payload))
                        accepted += 1
                    except ValueError:
                        cpp_refuses(engine, seat, action, payload, f"{where} step {step}")
                else:
                    try:
                        game.random_step()
                    except ValueError as error:
                        if json.loads(game.probe_info())["game_over"]:
                            break
                        raise Difference(f"{where} step {step}: the random player failed: {error}") from error
                for event in json.loads(game.take_events()):
                    error = engine.apply(json.dumps(event))
                    if error:
                        raise Difference(f"{where} step {step}: rust accepted {event}, c++ refused: {error}")
                same(game.engine_snapshot(), engine.snapshot(), f"{where} step {step}: state")
                snapshot = json.loads(engine.snapshot())
                seats = range(players) if step % 8 == 0 else [snapshot["current"]]
                for s in seats:
                    same(game.engine_legal(s), engine.legal(s), f"{where} step {step}: legal moves of seat {s}")
                steps += 1
                if snapshot["game_over"]:
                    finished += 1
                    break
            # After the end every action must be refused by both
            info = json.loads(game.probe_info())
            for _ in range(20 if info["game_over"] else 0):
                seat, action, payload = random_probe(info, rng)
                probes += 1
                try:
                    game.apply_random(seat, action, json.dumps(payload))
                    raise Difference(f"{where}: rust accepted {action} after the game ended")
                except ValueError:
                    pass
                cpp_refuses(engine, seat, action, payload, f"{where} after the end")
        except Difference as difference:
            return {"difference": str(difference)}
    return {"games": games, "finished": finished, "steps": steps, "probes": probes, "accepted": accepted}


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--games", type=int, default=200)
    parser.add_argument("--seed", type=int, default=1, help="the first game's seed; game i uses seed + i")
    parser.add_argument("--workers", type=int, default=os.cpu_count())
    parser.add_argument("--probe-rate", type=float, default=0.3, help="share of steps that are random probes")
    parser.add_argument("--max-steps", type=int, default=5_000, help="cap on steps per game")
    args = parser.parse_args(argv)

    started = time.perf_counter()
    try:
        set_indices()
    except Difference as difference:
        print(f"DIFFERENCE: {difference}")
        return 1
    chunk = 50
    jobs = [(args.seed + i, min(chunk, args.games - i), args.probe_rate, args.max_steps) for i in range(0, args.games, chunk)]
    total = {"games": 0, "finished": 0, "steps": 0, "probes": 0, "accepted": 0}
    with multiprocessing.Pool(args.workers) as pool:
        for result in pool.imap_unordered(play, jobs):
            if "difference" in result:
                pool.terminate()
                print(f"DIFFERENCE: {result['difference']}")
                return 1
            for key in total:
                total[key] += result[key]
    seconds = time.perf_counter() - started
    print(
        f"rust vs c++: {total['games']} games ({total['finished']} to the end), {total['steps']} steps, "
        f"{total['probes']} probes ({total['accepted']} accepted), no differences, "
        f"{seconds:.1f} s on {args.workers} workers"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
