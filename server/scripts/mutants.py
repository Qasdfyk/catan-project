"""
Tests the differential test: plants one bug at a time in a copy of the Rust
rules and checks that difftest.py finds it. A bug it misses is a hole in the
test, or a change no game can show.

  backend/.venv/bin/python server/scripts/mutants.py            all of them
  backend/.venv/bin/python server/scripts/mutants.py 3 7        some of them
  backend/.venv/bin/python server/scripts/mutants.py --cpp 10   against the C++ rules
                                                                (difftest_cpp.py) instead

Each mutant builds the module in its own copy, so a difftest running at the
same time is not disturbed. It takes a few minutes per mutant.
"""
import os
import shutil
import subprocess
import sys
import tempfile

SERVER = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PYTHON = os.path.join(os.path.dirname(SERVER), "backend", ".venv", "bin", "python")
DIFFTEST_ARGS = ["--games", "16", "--max-records", "10"]
# difftest_cpp.py compares no views, so mutants of views.rs are out of its reach
CPP_ARGS = ["--games", "3000"]

# (file, original, mutant, what it breaks)
MUTANTS = [
    ("rules/src/game.rs", "const LONGEST_ROAD_MIN_LENGTH: i64 = 5;", "const LONGEST_ROAD_MIN_LENGTH: i64 = 4;",
     "Longest Road from 4 roads"),
    ("rules/src/game.rs", "> available && shares.len() > 1", "> available && shares.len() > 0",
     "a single receiver gets nothing from a short bank"),
    ("rules/src/game.rs", "Some(b) => b.owner == color,", "Some(_) => true,",
     "an opponent's building no longer blocks a road"),
    ("rules/src/game.rs", "if used != 0 && self.buildings[node]", "if false && self.buildings[node]",
     "an opponent's building no longer cuts the longest road"),
    ("rules/src/game.rs", "if knights <= previous.knights_played {", "if knights < previous.knights_played {",
     "a tie takes the Largest Army"),
    ("rules/src/game.rs", "&& !self.is_protected(thief, p)\n", "\n",
     "the friendly robber's victims can be robbed"),
    ("rules/src/game.rs", "if cards.iter().any(|&n| n < 0) {", "if cards.iter().any(|&n| n < -1) {",
     "a discard of -1 cards passes the first check"),
    ("rules/src/actions.rs", "const MAX_CARDS_IN_ONE_DISCARD: i64 = 200;", "const MAX_CARDS_IN_ONE_DISCARD: i64 = 3;",
     "the card limit of a payload"),
    ("rules/src/game.rs", "} else if owned(PortType::Generic) {", "} else if owned(PortType::Wood) {",
     "a 3:1 port no longer counts"),
    ("rules/src/game.rs", "if allowed.is_empty() { hexes", "if allowed.len() < 3 { hexes",
     "the friendly robber's fallback comes too early"),
    ("rules/src/views.rs", "dev_card_count: p.dev_cards.len() + p.new_dev_cards.len(),", "dev_card_count: p.dev_cards.len(),",
     "the public view forgets cards bought this turn"),
    ("rules/src/game.rs", "if resource != Resource::Desert && self.bank_count(resource) > 0 {",
     "if resource != Resource::Desert && self.bank_count(resource) >= 0 {",
     "the setup pays from an empty bank"),
    ("rules/src/game.rs", "self.setup_queue.remove(0);", "self.setup_queue.pop();",
     "the snake draft loses its order"),
    ("rules/src/actions.rs", '"respond_trade" => Action::RespondTrade(payload.get("accept") == Some(&Value::Bool(true))),',
     '"respond_trade" => Action::RespondTrade(payload.get("accept").is_some_and(|v| v != &Value::Bool(false))),',
     "a non-boolean answer accepts a trade"),
]


def run(selected, cpp=False):
    test = os.path.join(SERVER, "difftest_cpp.py" if cpp else "difftest.py")
    args = CPP_ARGS if cpp else DIFFTEST_ARGS
    work = tempfile.mkdtemp(prefix="catan-mutants-")
    shutil.copytree(SERVER, os.path.join(work, "server"), ignore=shutil.ignore_patterns("target"))
    env = dict(os.environ, CARGO_TARGET_DIR=os.path.join(work, "target"), PYO3_PYTHON=os.path.realpath(PYTHON))
    module_dir = os.path.join(work, "py")
    os.makedirs(module_dir)
    missed = []
    try:
        for number in selected:
            path, original, mutant, what = MUTANTS[number - 1]
            source = os.path.join(work, "server", path)
            with open(source) as file:
                text = file.read()
            if text.count(original) != 1:
                sys.exit(f"mutant {number}: the original line is not in {path} exactly once")
            with open(source, "w") as file:
                file.write(text.replace(original, mutant))
            try:
                subprocess.run(["cargo", "build", "--release", "-q", "-p", "catan-rules-py",
                                "--manifest-path", os.path.join(work, "server", "Cargo.toml")], env=env, check=True)
                shutil.copy(os.path.join(work, "target", "release", "libcatan_rules.so"), os.path.join(module_dir, "catan_rules.so"))
                result = subprocess.run([PYTHON, test, *args],
                                        env=dict(env, CATAN_RULES_PY=module_dir), capture_output=True, text=True)
            finally:
                with open(source, "w") as file:
                    file.write(text)
            found = [line for line in result.stdout.splitlines() if line.startswith("DIFFERENCE")]
            print(f"{number:2} {'caught' if found else 'MISSED'}  {what}")
            if found:
                print(f"     {found[0][:150]}")
            else:
                missed.append(number)
    finally:
        shutil.rmtree(work)
    print(f"\n{len(selected) - len(missed)}/{len(selected)} caught" + (f", missed: {missed}" if missed else ""))


if __name__ == "__main__":
    cpp = "--cpp" in sys.argv
    numbers = [int(a) for a in sys.argv[1:] if a != "--cpp"]
    run(numbers or list(range(1, len(MUTANTS) + 1)), cpp)
