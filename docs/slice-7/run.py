"""Rung 7's in-game run: the canary test game with a watched copy of patina-grapple.

Launches `patina watch` on the copy and the game (MANIFOLD_TEST_LAUNCH=1,
MANIFOLD_MUTE=1, a throwaway MANIFOLD_HOME, a frame strip ten times a second,
150 ms of simulated latency each way with the engine's development network shim),
with the crew carrying the grapple (grapple-crew/), and plays:

1. a wall of hull plating 22 m ahead (the startup console's `fill`), the view turned
   to face it and raised a little;
2. the grapple held with the right mouse button (its default binding, through the
   real input path) for 2.5 s: the hook strikes the wall, the player is pulled up
   to it and hangs there while the button is held, and falls when it is let go;
3. a live edit to the pull's step (half the speed), saved while the game runs: the
   server's motion kind and the player's own reload; the player is put back where they
   started, the view raised again, and the second grapple pulls at half the speed.

The console logs the server's copy of the grapple and the body's position every
second.
"""
import os
import subprocess
import threading
import time

RUN = os.environ["RUN"]  # a scratch folder holding a copy of tests/mods/patina-grapple
ENGINE = os.environ["ENGINE"]  # the engine checkout
GAME = os.environ["GAME"]  # canary, built at local-release
PATINA = os.environ["PATINA"]  # the patina CLI
HERE = os.path.dirname(os.path.abspath(__file__))
PATINA_LANG = os.path.join(HERE, "..", "..")
GRAPPLE = os.path.join(RUN, "patina-grapple")
SRC = os.path.join(GRAPPLE, "scripts", "pull.pta")
STANDINS = os.path.join(PATINA_LANG, "tests", "mods", "base-standins")
CREW = os.path.join(HERE, "grapple-crew")
LOG = open(os.path.join(RUN, "game.log"), "w", encoding="utf-8")
T0 = time.time()


def note(line):
    LOG.write(f"{time.time() - T0:8.3f} {line}\n")
    LOG.flush()


PUBLIC = "patina-grapple:grapple--public"
console = ["time set 10:00", "time scale 0", "scripts watch on",
           # A wall 22 m ahead, face it, and look a little up at it.
           "@2 tp ~ ~ ~ 0 0",
           "@3 fill ~-6 ~ ~-23 ~6 ~16 ~-22 canary-station:hull",
           "@15 !console /scripts problems",
           # Back to the start for the second grapple, after the edit.
           "@19 tp 0.5 33 0.5 0 0",
           "@30 !console /scripts problems",
           "@31 scripts cost"]
for t in range(4, 32):
    console.append(f"@{t} entity get @s {PUBLIC}")
    console.append(f"@{t} entity get @s manifold-sim:position")

env = dict(os.environ)
env.update({
    "MANIFOLD_TEST_LAUNCH": "1",
    "MANIFOLD_MUTE": "1",
    "MANIFOLD_HOME": os.path.join(RUN, "home"),
    "MANIFOLD_FRAME_STRIP": os.path.join(RUN, "frames"),
    "MANIFOLD_FRAME_STRIP_SECS": "0.1",
    "MANIFOLD_NET_DELAY_MS": "150",
    "MANIFOLD_DEV_MODS": ";".join([GRAPPLE, STANDINS, CREW]),
    "MANIFOLD_STARTUP_CONSOLE": ";".join(console),
    "RUST_LOG": "info",
})

watch = subprocess.Popen([PATINA, "watch", GRAPPLE, "--engine", ENGINE, "--with", STANDINS,
                          "--with", CREW],
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                         encoding="utf-8", errors="replace")


def pump_watch():
    for line in watch.stdout:
        note("[patina] " + line.rstrip())


threading.Thread(target=pump_watch, daemon=True).start()
time.sleep(3)
# Raise the view a little at the wall, then hold the grapple twice: before the edit
# and after it.
mouse = os.environ.get("MOUSE", "move:3000:300:0:-250,right:7000:2500,move:21000:300:0:-250,right:24000:2500")
game = subprocess.Popen([GAME, "--mouse-script", mouse], cwd=ENGINE, env=env,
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
    if s["ready"] and s["edited"] is None and time.time() - s["ready"] > 16:
        with open(SRC, encoding="utf-8") as f:
            text = f.read()
        with open(SRC, "w", encoding="utf-8", newline="") as f:
            f.write(text.replace("return .keep(to.normal * speed)",
                                 "return .keep(to.normal * speed * 0.5)"))
        note("## SAVED: the pull at half its speed")
        state["edited"] = time.time()
        print("edited", round(time.time() - T0, 1), flush=True)
    if s["ready"] and time.time() - s["ready"] > 34:
        break
print("stopping", flush=True)
note("## STOP")
game.terminate()
watch.terminate()
time.sleep(2)
LOG.close()
