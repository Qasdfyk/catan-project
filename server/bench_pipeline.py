"""
What the server does for one action, without Redis, in game.py: load the
saved state, apply the action, save the state, and build the views it sends
(public, and private for every seat). Replays every event of the given game
records; rules/examples/pipeline.rs does the same in Rust.

  backend/.venv/bin/python server/bench_pipeline.py ~/dev/catan/records/levels2
"""
import glob
import json
import os
import sys
import time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "backend"))

from app.services import game_record  # noqa: E402
from app.services.actions import apply_action  # noqa: E402
from app.services.serializer import GameSerializer  # noqa: E402
from app.services.views import private_view, public_view  # noqa: E402

records = []
for directory in sys.argv[1:]:
    for path in sorted(glob.glob(os.path.join(directory, "*.json"))):
        with open(path) as file:
            records.append(json.load(file))

actions = 0
started = time.perf_counter()
for record in records:
    game = game_record._start(record)
    room = {"room_id": "x", "version": 0, "status": "playing", "host_seat": 0, "seats": [{"name": p.name} for p in game.players]}
    state = json.dumps(GameSerializer.game_to_dict(game))
    for index, event in enumerate(record["events"]):
        game = GameSerializer.dict_to_game(json.loads(state))
        game.rng = game_record._RecordedChance(index, event.get("outcome", {}))
        apply_action(game, event["seat"], event["action"], event["payload"])
        state = json.dumps(GameSerializer.game_to_dict(game))
        json.dumps({
            "events": game.take_events(),
            "public": public_view(room, game),
            "private": {str(s): private_view(game, s) for s in range(len(game.players))},
        })
        actions += 1
seconds = time.perf_counter() - started
print(f"python: {len(records)} games, {actions} actions, {seconds * 1e6 / actions:.1f} us per action, {actions / seconds:.0f} actions/s on one core")
