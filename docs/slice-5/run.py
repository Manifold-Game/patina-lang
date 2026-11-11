"""Rung 5's in-game run: the canary test game with a watched copy of patina-koth.

Launches `patina watch` on the copy and the game (MANIFOLD_TEST_LAUNCH=1,
MANIFOLD_MUTE=1, a throwaway MANIFOLD_HOME, a frame strip), reads the game's log,
and makes two edits while it plays:

1. mid-round: a synced var `round` (counted at each countdown);
2. mid-round, later: a change to the round's fields and to what `wait 1s` keeps, with
   `on load` to restart a lost round.

Then it lets the restarted round play for a while and stops everything.
"""
import os
import subprocess
import sys
import threading
import time

RUN = os.environ["RUN"]  # a scratch folder holding a copy of tests/mods/patina-koth (min_players 1, a 20 s round)
ENGINE = os.environ["ENGINE"]  # the engine checkout
PATINA_LANG = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
KOTH = os.path.join(RUN, "patina-koth")
SRC = os.path.join(KOTH, "scripts", "king_of_the_hill.pta")
GAME = os.environ["GAME"]  # canary, built at local-release
PATINA = os.environ["PATINA"]  # the patina CLI
LOG = open(os.path.join(RUN, "game.log"), "w", encoding="utf-8")
T0 = time.time()


def note(line):
    LOG.write(f"{time.time() - T0:8.3f} {line}\n")
    LOG.flush()


def edit(fn, what):
    with open(SRC, encoding="utf-8") as f:
        s = f.read()
    t = fn(s)
    assert t != s, what
    with open(SRC, "w", encoding="utf-8", newline="") as f:
        f.write(t)
    note(f"## SAVED: {what}")


def edit1(s):
    return s.replace("    sync var time_left = 0s\n",
                     "    sync var time_left = 0s\n    sync var round = 0\n").replace(
        "        phase = .countdown\n", "        phase = .countdown\n        round += 1\n")


ON_LOAD = """    on load {
        if phase != .waiting { rounds = start run_rounds() }
    }

    on player_left(player: Player) {"""


def edit2(s):
    return (s.replace("    sync var round = 0\n", "    sync var round = 0\n    sync var best = 0\n")
            .replace("        while time_left > 0 {", "        let bonus = 2\n        while time_left > 0 {")
            .replace("score.award(1, to: team)", "score.award(bonus, to: team)")
            .replace("    on player_left(player: Player) {", ON_LOAD))


console = ["time set 10:00", "time scale 0",
           "@3 entity spawn patina-koth:hill",
           "@4 entity place #6",
           "@5 entity set #3 patina-koth:king_of_the_hill--settings.hill 6",
           "@6 entity settings #3"]
for t in range(8, 120, 3):
    console.append(f"@{t} entity get #3 patina-koth:king_of_the_hill--public")
    if t % 6 == 2:
        console.append(f"@{t} entity get #3 patina-koth:scoreboard--public")
for t in (20, 50, 64):
    console.append(f"@{t} scripts tasks")

env = dict(os.environ)
env.update({
    "MANIFOLD_TEST_LAUNCH": "1",
    "MANIFOLD_MUTE": "1",
    "MANIFOLD_HOME": os.path.join(RUN, "home"),
    "MANIFOLD_FRAME_STRIP": os.path.join(RUN, "frames"),
    "MANIFOLD_DEV_MODS": ";".join([KOTH, os.path.join(PATINA_LANG, "tests", "mods", "base-standins"),
                                   os.path.join(os.path.dirname(os.path.abspath(__file__)), "koth-round-hud")]),
    "MANIFOLD_STARTUP_CONSOLE": ";".join(console),
    "RUST_LOG": "info",
})

watch = subprocess.Popen([PATINA, "watch", KOTH, "--engine", ENGINE, "--with",
                          os.path.join(PATINA_LANG, "tests", "mods", "base-standins")],
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8",
                         errors="replace")


def pump_watch():
    for line in watch.stdout:
        note("[patina] " + line.rstrip())


threading.Thread(target=pump_watch, daemon=True).start()
time.sleep(3)
game = subprocess.Popen([GAME], cwd=ENGINE, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                        text=True, encoding="utf-8", errors="replace")

state = {"playing": 0, "starts": 0, "edit1": None, "edit2": None, "restarted": None, "ready": False}
lock = threading.Lock()


def pump_game():
    for line in game.stdout:
        line = line.rstrip()
        note(line)
        with lock:
            if "MANIFOLD_STARTUP=ready" in line:
                state["ready"] = True
            if "MANIFOLD_STARTUP=failed" in line:
                print("FAILED", line, flush=True)
            if "phase=variant 2()" in line:
                state["playing"] += 1
            if "base:title: Round starting!" in line:
                state["starts"] += 1
                print("start", state["starts"], round(time.time() - T0, 1), flush=True)


threading.Thread(target=pump_game, daemon=True).start()
deadline = time.time() + 600
while time.time() < deadline and game.poll() is None:
    time.sleep(0.25)
    with lock:
        s = dict(state)
    now = time.time()
    if s["edit1"] is None and s["playing"] >= 2:
        edit(edit1, "a synced var `round`, counted at each countdown")
        state["edit1"] = now
        print("edit 1", round(now - T0, 1), flush=True)
    elif s["edit1"] and s["edit2"] is None and s["starts"] >= 2 and s["playing"] >= 10:
        # The second round is playing: change its fields and what its wait keeps.
        edit(edit2, "a synced var `best`, a local `bonus` kept across `wait 1s`, and `on load`")
        state["edit2"] = now
        state["starts_at_edit2"] = s["starts"]
        print("edit 2", round(now - T0, 1), flush=True)
    elif s["edit2"] and s["restarted"] is None and s["starts"] > state["starts_at_edit2"]:
        state["restarted"] = now
        print("restarted", round(now - T0, 1), flush=True)
    elif s["restarted"] and now - s["restarted"] > 18:
        break
print("stopping", flush=True)
note("## STOP")
game.terminate()
watch.terminate()
time.sleep(2)
LOG.close()
