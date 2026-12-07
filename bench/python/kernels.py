"""The speed benchmark's CPython row (patina-manifold's docs/performance.md): the five kernels as a
Python programmer writes them, each run WARM times and then timed RUNS times
in-process. One JSON line per kernel on stdout.

    python3 kernels.py [kernel...]
"""

import json
import math
import os
import sys
import time

# BENCH_WARM and BENCH_RUNS change them, for a quick check of the answers.
WARM = int(os.environ.get("BENCH_WARM", 3))
RUNS = int(os.environ.get("BENCH_RUNS", 9))

INTS_N = 100_000
FLOATS_SIDE = 400
FLOATS_ITERS = 100
STRUCTS_STEPS = 300_000
MAPS_DRAWS = 100_000
MAPS_BUCKETS = 256
STRINGS_KEYS = 100_000


def ints(top):
    total = 0
    for start in range(1, top + 1):
        n = start
        while n != 1:
            if n % 2 == 0:
                n //= 2
            else:
                n = 3 * n + 1
            total += 1
    return total


def floats(side, most):
    inside = 0
    for py in range(side):
        ci = py * 2.0 / side - 1.0
        for px in range(side):
            cr = px * 3.0 / side - 2.0
            zr = 0.0
            zi = 0.0
            i = 0
            while i < most and zr * zr + zi * zi <= 4.0:
                t = zr * zr - zi * zi + cr
                zi = 2.0 * zr * zi + ci
                zr = t
                i += 1
            if i == most:
                inside += 1
    return inside


class V:
    __slots__ = ("x", "y", "z")

    def __init__(self, x, y, z):
        self.x = x
        self.y = y
        self.z = z

    def plus(self, other):
        return V(self.x + other.x, self.y + other.y, self.z + other.z)

    def times(self, k):
        return V(self.x * k, self.y * k, self.z * k)

    def dot(self, other):
        return self.x * other.x + self.y * other.y + self.z * other.z


def structs(count):
    pos = V(1.0, 0.5, -0.25)
    vel = V(0.0, 1.0, 0.0)
    dt = 0.001
    energy = 0.0
    for _ in range(count):
        acc = pos.times(-4.0).plus(vel.times(-0.1))
        vel = vel.plus(acc.times(dt))
        pos = pos.plus(vel.times(dt))
        energy += vel.dot(vel) + 4.0 * pos.dot(pos)
    return math.floor(energy * 1000.0)


def maps(draws, buckets):
    counts = {}
    seed = 12345
    for _ in range(draws):
        seed = seed * 16807 % 2147483647
        key = seed % buckets
        counts[key] = counts.get(key, 0) + 1
    check = 0
    for key, count in counts.items():
        check += key * count
    return check


def strings(count):
    hits = 0
    for i in range(1, count + 1):
        key = f"quest{i % 97}/task{i % 13}"
        if key.startswith("quest1"):
            hits += 1
        if key.startswith("quest42/"):
            if key[8:] == "task7":
                hits += 1000
    return hits


KERNELS = [
    ("ints", lambda: ints(INTS_N)),
    ("floats", lambda: floats(FLOATS_SIDE, FLOATS_ITERS)),
    ("structs", lambda: structs(STRUCTS_STEPS)),
    ("maps", lambda: maps(MAPS_DRAWS, MAPS_BUCKETS)),
    ("strings", lambda: strings(STRINGS_KEYS)),
]


def main():
    only = sys.argv[1:]
    for name, kernel in KERNELS:
        if only and name not in only:
            continue
        # The first warm-up run gives the answer the measured runs must repeat.
        result = kernel()
        for _ in range(WARM - 1):
            kernel()
        runs = []
        for _ in range(RUNS):
            started = time.perf_counter()
            got = kernel()
            runs.append(round((time.perf_counter() - started) * 1e6, 1))
            assert got == result, f"{name} gave two answers"
        print(json.dumps({"lang": "cpython", "kernel": name, "result": result, "runs_us": runs}), flush=True)


if __name__ == "__main__":
    main()
