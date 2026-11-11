"""Rung 6's in-game run: the canary test game with a watched copy of patina-frost.

Launches `patina watch` on the copy and the game (MANIFOLD_TEST_LAUNCH=1,
MANIFOLD_MUTE=1, a throwaway MANIFOLD_HOME, a frame strip ten times a second,
150 ms of simulated latency each way with the engine's development network shim),
with the crew carrying the staff (frost-crew/), and plays:

1. two casts at the floor: the HUD's count goes up the frame after the press,
   before the server has heard of it, and the server's answer agrees;
2. a cast the server refuses: the server freezes the staff (`entity set`) as the
   player presses, so the player's machine predicts a cast the server won't make;
   the count goes up, then back, and the server's `frozen` shows;
3. a live edit to the predicted handler (a cast counts two), saved while the game
   runs: the server and the player's own client instance reload, and the next cast
   predicts two at once, which the server keeps.

The console logs the server's copy of the staff every second.
"""
import os
import subprocess
import threading
import time

RUN = os.environ["RUN"]  # a scratch folder holding a copy of tests/mods/patina-frost
ENGINE = os.environ["ENGINE"]  # the engine checkout
GAME = os.environ["GAME"]  # canary, built at local-release
PATINA = os.environ["PATINA"]  # the patina CLI
HERE = os.path.dirname(os.path.abspath(__file__))
PATINA_LANG = os.path.join(HERE, "..", "..")
FROST = os.path.join(RUN, "patina-frost")
SRC = os.path.join(FROST, "scripts", "frost_staff.pta")
STANDINS = os.path.join(PATINA_LANG, "tests", "mods", "base-standins")
CREW = os.path.join(HERE, "frost-crew")
LOG = open(os.path.join(RUN, "game.log"), "w", encoding="utf-8")
T0 = time.time()


def note(line):
    LOG.write(f"{time.time() - T0:8.3f} {line}\n")
    LOG.flush()


PUBLIC = "patina-frost:frost_staff--public"
console = ["time set 10:00", "time scale 0", "scripts watch on",
           "@5 !hold patina-frost:cast 2",
           "@9 !hold patina-frost:cast 2",
           # The server freezes the staff as the player presses: the press reaches
           # the server after the freeze, the freeze reaches the player after it.
           f"@13 entity set @s {PUBLIC}.frozen true",
           "@13 !hold patina-frost:cast 2",
           "@15 !console /scripts problems",
           f"@17 entity set @s {PUBLIC}.frozen false",
           # After the live edit (made by this script at about 20 s).
           "@27 !hold patina-frost:cast 2",
           "@30 !console /scripts problems",
           "@32 scripts cost --labels"]
for t in range(3, 34):
    console.append(f"@{t} entity get @s {PUBLIC}")

env = dict(os.environ)
env.update({
    "MANIFOLD_TEST_LAUNCH": "1",
    "MANIFOLD_MUTE": "1",
    "MANIFOLD_HOME": os.path.join(RUN, "home"),
    "MANIFOLD_FRAME_STRIP": os.path.join(RUN, "frames"),
    "MANIFOLD_FRAME_STRIP_SECS": "0.1",
    "MANIFOLD_NET_DELAY_MS": "150",
    "MANIFOLD_DEV_MODS": ";".join([FROST, STANDINS, CREW]),
    "MANIFOLD_STARTUP_CONSOLE": ";".join(console),
    "RUST_LOG": "info",
})

watch = subprocess.Popen([PATINA, "watch", FROST, "--engine", ENGINE, "--with", STANDINS,
                          "--with", CREW],
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                         encoding="utf-8", errors="replace")


def pump_watch():
    for line in watch.stdout:
        note("[patina] " + line.rstrip())


threading.Thread(target=pump_watch, daemon=True).start()
time.sleep(3)
# Look down at the floor once the player exists, so the trace meets it.
game = subprocess.Popen([GAME, "--mouse-script", "move:1500:400:0:900"], cwd=ENGINE, env=env,
                        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                        encoding="utf-8", errors="replace")

state = {"ready": None, "edited": None, "failed": None}
lock = threading.Lock()


def pump_game():
    for line in game.stdout:
        line = line.rstrip()
        note(line)
        with lock:
            if "MANIFOLD_STARTUP=ready" in line and state["ready"] is None:
                state["ready"] = time.time()
                print("ready", round(time.time() - T0, 1), flush=True)
            if "MANIFOLD_STARTUP=failed" in line:
                state["failed"] = line
                print("FAILED", line, flush=True)


threading.Thread(target=pump_game, daemon=True).start()
deadline = time.time() + 300
while time.time() < deadline and game.poll() is None:
    time.sleep(0.25)
    with lock:
        s = dict(state)
    if s["failed"]:
        break
    if s["ready"] and s["edited"] is None and time.time() - s["ready"] > 20:
        with open(SRC, encoding="utf-8") as f:
            text = f.read()
        with open(SRC, "w", encoding="utf-8", newline="") as f:
            f.write(text.replace("casts += 1", "casts += 2"))
        note("## SAVED: a cast counts two")
        state["edited"] = time.time()
        print("edited", round(time.time() - T0, 1), flush=True)
    if s["ready"] and time.time() - s["ready"] > 36:
        break
print("stopping", flush=True)
note("## STOP")
game.terminate()
watch.terminate()
time.sleep(2)
LOG.close()
