"""Print the speed benchmark's tables (docs/performance.md) from a results file that
bench/run.sh wrote: one JSON line a row.

    python3 table.py results/<file>.jsonl
"""

import json
import statistics
import sys

LANGS = ["native", "rust-wasm", "patina", "luajit", "luau-codegen", "luau", "lua54", "gdscript", "cpython"]
NAMES = {
    "native": "native Rust",
    "rust-wasm": "Rust wasm guest",
    "patina": "Patina",
    "luajit": "LuaJIT 2.1",
    "lua54": "Lua 5.4",
    "luau": "Luau",
    "luau-codegen": "Luau --codegen",
    "gdscript": "GDScript",
    "cpython": "CPython 3.14",
}
KERNELS = ["ints", "floats", "structs", "maps", "strings"]


def load(path):
    rows, meta = {}, {}
    with open(path) as f:
        for line in f:
            r = json.loads(line)
            if r.get("meta"):
                meta = r
                continue
            rows[(r["lang"], r["kernel"])] = r
    return meta, rows


def median(r, field="runs_us"):
    return statistics.median(float(v) for v in r[field])


def ms(us):
    return f"{us / 1000:.2f}" if us < 100_000 else f"{us / 1000:.0f}"


def times(x):
    return f"{x:.2f}×" if x < 10 else f"{x:.0f}×"


def main():
    meta, rows = load(sys.argv[1])
    if meta:
        print(
            f"head {meta['head']}, engine {meta['engine']}, cores {meta['cpus']}, "
            f"{meta['rustc']}, {meta['python']}, {meta['lua']}, {meta['luajit']}"
            + (" (CHECK: one run each, not a measurement)" if meta.get("check") else "")
        )
        print()
    langs = [l for l in LANGS if any((l, k) in rows for k in KERNELS)]

    print("Median wall time of one run, ms (min-max over the measured runs):")
    print()
    print("| Kernel | " + " | ".join(NAMES[l] for l in langs) + " |")
    print("|---|" + "---:|" * len(langs))
    for k in KERNELS:
        cells = []
        for l in langs:
            r = rows.get((l, k))
            if r is None:
                cells.append("–")
                continue
            vals = [float(v) for v in r["runs_us"]]
            cells.append(f"{ms(median(r))} ({ms(min(vals))}–{ms(max(vals))})")
        print(f"| `{k}` | " + " | ".join(cells) + " |")
    print()

    def ratio(a, b, k):
        ra, rb = rows.get((a, k)), rows.get((b, k))
        if ra is None or rb is None:
            return None
        return median(ra) / median(rb)

    print("Ratios of medians (above 1: the first is slower):")
    print()
    cols = [
        ("patina", "native"),
        ("patina", "rust-wasm"),
        ("rust-wasm", "native"),
        ("luajit", "native"),
        ("lua54", "patina"),
        ("cpython", "patina"),
        ("luajit", "patina"),
        ("luau", "patina"),
        ("luau-codegen", "patina"),
        ("gdscript", "patina"),
    ]
    cols = [(a, b) for a, b in cols if any(ratio(a, b, k) is not None for k in KERNELS)]
    print("| Kernel | " + " | ".join(f"{NAMES[a]} / {NAMES[b]}" for a, b in cols) + " |")
    print("|---|" + "---:|" * len(cols))
    for k in KERNELS:
        cells = []
        for a, b in cols:
            x = ratio(a, b, k)
            cells.append("–" if x is None else times(x))
        print(f"| `{k}` | " + " | ".join(cells) + " |")
    geo = []
    for a, b in cols:
        xs = [ratio(a, b, k) for k in KERNELS]
        xs = [x for x in xs if x is not None]
        geo.append(times(statistics.geometric_mean(xs)) if xs else "–")
    print("| geometric mean | " + " | ".join(geo) + " |")
    print()

    print("Fuel of one run in the engine (deterministic: one unit a wasm operator):")
    print()
    print("| Kernel | Patina | Rust wasm guest | Patina / Rust | Patina's fuel per µs |")
    print("|---|---:|---:|---:|---:|")
    for k in KERNELS + ["idle", "scouts"]:
        p, r = rows.get(("patina", k)), rows.get(("rust-wasm", k))
        if p is None or r is None:
            continue
        pf, rf = median(p, "fuel"), median(r, "fuel")
        per = median(p) and pf / median(p)
        label = f"`{k}`" + (" (per scout)" if k == "scouts" else "")
        print(f"| {label} | {pf:,.0f} | {rf:,.0f} | {times(pf / rf) if rf else '–'} | {per:,.0f} |")
    print()

    sandbox = ["native", "wasm", "wasm+meter", "wasm+meter+nan", "rust-wasm"]
    if any(("wasm", k) in rows for k in KERNELS):
        print("The sandbox taken apart: the Rust kernels' median ms, and over native:")
        print()
        heads = ["native", "bare wasm", "+ fuel meter", "+ meter + NaN rewrite", "the Rust guest in the engine"]
        print("| Kernel | " + " | ".join(heads) + " |")
        print("|---|" + "---:|" * len(heads))
        for k in KERNELS + ["ints-checked"]:
            base = rows.get(("native", k))
            cells = []
            for l in sandbox:
                r = rows.get((l, k))
                if r is None or base is None:
                    cells.append("–")
                else:
                    cells.append(f"{ms(median(r))} ({times(median(r) / median(base))})")
            label = f"`{k}`" if k != "ints-checked" else "`ints` with Patina's checks (diagnostic)"
            print(f"| {label} | " + " | ".join(cells) + " |")
        print()
        print("Fuel of one run, the bare module metered, beside Patina's in the engine:")
        print()
        print("| Kernel | Rust, metered | Patina |")
        print("|---|---:|---:|")
        for k in KERNELS + ["ints-checked"]:
            r = rows.get(("wasm+meter", k))
            p = rows.get(("patina", "ints" if k == "ints-checked" else k))
            if r is None or "fuel" not in r:
                continue
            label = f"`{k}`" if k != "ints-checked" else "`ints` with Patina's checks"
            print(f"| {label} | {median(r, 'fuel'):,.0f} | {median(p, 'fuel'):,.0f} |" if p else f"| {label} | {median(r, 'fuel'):,.0f} | – |")
        print()

    diag = [
        ("ints-by-adding", "ints", "`ints` with `n + n + n + 1` (no checked multiply)"),
        ("maps-no-map", "maps", "`maps` without the map (the draws alone)"),
        ("maps-16-buckets", "maps", "`maps` with 16 buckets, not 256"),
        ("structs-flat", "structs", "`structs` with `V`'s methods written out (no calls)"),
    ]
    if any(("patina-diag", d) in rows for d, _, _ in diag):
        print("Patina's diagnostics: a kernel with one cost taken away, against the kernel:")
        print()
        print("| Variant | ms | the kernel's ms | fuel | the kernel's fuel |")
        print("|---|---:|---:|---:|---:|")
        for d, k, what in diag:
            r, base = rows.get(("patina-diag", d)), rows.get(("patina", k))
            if r is None or base is None:
                continue
            print(
                f"| {what} | {ms(median(r))} | {ms(median(base))} | "
                f"{median(r, 'fuel'):,.0f} | {median(base, 'fuel'):,.0f} |"
            )
        print()

    for k, what in [("idle", "a timer whose body only counts"), ("scouts", "one scout's run")]:
        p, r = rows.get(("patina", k)), rows.get(("rust-wasm", k))
        if p is None or r is None:
            continue
        print(
            f"`{k}` ({what}): Patina {median(p):.1f} µs, the Rust guest {median(r):.1f} µs "
            f"({times(median(p) / median(r)) if median(r) else '–'}); "
            f"the tick {median(p, 'tick_us'):.0f} and {median(r, 'tick_us'):.0f} µs; "
            f"answers {p['result']} and {r['result']}"
        )


if __name__ == "__main__":
    main()
