#!/usr/bin/env python3
"""The compatibility oracle: what the `patina` command line says of every source.

    python tools/oracle/oracle.py capture --patina <patina.exe> --out <record.json>
    python tools/oracle/oracle.py compare <baseline.json> <new.json>
    python tools/oracle/oracle.py list

`capture` checks and builds every case (`units.py`, `corpus.py`) with the given binary
and writes one stable, sorted JSON record. `compare` prints what differs, by case, and
exits 1 when anything does. `list` prints the cases. See README.md.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

from corpus import corpus_units  # noqa: E402
from diff import compare_records  # noqa: E402
from runner import Normaliser, Workspace  # noqa: E402
from units import base_packs, e2e_units, ordered_deps, real_units, version_req  # noqa: E402

REPO = HERE.parent.parent
FORMAT = 1


def all_units(repo: Path, base: Path) -> dict:
    """Every unit, by label."""
    reals, label_of_id = real_units(repo, base)
    by_label = {u.label: u for u in reals}
    packs = base_packs(base)
    pack_label = {p.id: p.label for p in packs}
    pack_needs = {p.label: [pack_label[i] for i in p.needs if i in pack_label] for p in packs}
    base_labels = ordered_deps([p.label for p in packs], lambda l: pack_needs[l])
    base_reqs = [(p.id, version_req(p.version)) for p in sorted(packs, key=lambda p: p.id)]
    units = reals + e2e_units(repo, by_label) + corpus_units(repo, base_labels, base_reqs)
    out = {}
    for u in units:
        if u.label in out:
            raise SystemExit(f"oracle: two units are labelled {u.label}")
        out[u.label] = u
    for u in out.values():
        for d in u.deps:
            if d not in out:
                raise SystemExit(f"oracle: {u.label} depends on {d}, which is no unit")
    return out


def git_head(path: Path) -> str:
    """The commit a checkout is at, and `+dirty` when its tracked files differ."""
    head = subprocess.run(
        ["git", "-C", str(path), "rev-parse", "HEAD"], capture_output=True, text=True
    ).stdout.strip()
    dirty = subprocess.run(
        ["git", "-C", str(path), "status", "--porcelain", "--untracked-files=no"],
        capture_output=True,
        text=True,
    ).stdout.strip()
    return head + ("+dirty" if dirty else "")


def capture(args) -> int:
    engine = Path(args.engine).resolve()
    base = Path(args.base).resolve()
    patina = Path(args.patina).resolve()
    units = all_units(REPO, base)
    cases = sorted(l for l, u in units.items() if u.case)
    if args.only:
        cases = [c for c in cases if any(c.startswith(o) for o in args.only)]
    work_parent = Path(args.work).resolve() if args.work else REPO / "target" / "oracle"
    work_parent.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="work-", dir=work_parent))
    norm = Normaliser(work, engine)
    ws = Workspace(work, units)
    started = time.monotonic()
    ws.write_shared()
    records: dict[str, dict] = {}
    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        futures = {c: pool.submit(ws.run_case, c, patina, engine, norm) for c in cases}
        for c in cases:
            records[c] = futures[c].result()
    changed = ws.shared_changed()
    if not args.keep:
        shutil.rmtree(work, ignore_errors=True)
    if changed:
        print(f"oracle: a run wrote into the shared folders of {', '.join(changed)}", file=sys.stderr)
        return 2
    record = {
        "format": FORMAT,
        "inputs": {
            "repo": git_head(REPO),
            "engine": git_head(engine),
            "base": git_head(base),
        },
        "cases": records,
    }
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    with open(out, "w", encoding="utf-8", newline="") as f:
        json.dump(record, f, indent=1, sort_keys=True, ensure_ascii=False)
        f.write("\n")
    took = time.monotonic() - started
    print(f"oracle: {len(records)} cases in {took:.0f} s -> {out}")
    return 0


def compare(args) -> int:
    with open(args.baseline, encoding="utf-8") as f:
        old = json.load(f)
    with open(args.new, encoding="utf-8") as f:
        new = json.load(f)
    lines, differs = compare_records(old, new)
    for line in lines:
        print(line)
    return 1 if differs else 0


def list_cases(args) -> int:
    units = all_units(REPO, Path(args.base).resolve())
    for label in sorted(units):
        u = units[label]
        if u.case:
            print(f"{label}  [{u.kind}] with {len(u.deps)}")
    return 0


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="cmd", required=True)
    engine_default = os.environ.get("PATINA_MANIFOLD_ENGINE")
    base_default = os.environ.get("PATINA_MANIFOLD_BASE")

    c = sub.add_parser("capture", help="check and build every case; write the record")
    c.add_argument("--patina", required=True, help="the patina executable")
    c.add_argument("--out", required=True, help="the JSON record to write")
    c.add_argument("--engine", default=engine_default, required=engine_default is None,
                   help="engine checkout (default: PATINA_MANIFOLD_ENGINE)")
    c.add_argument("--base", default=base_default, required=base_default is None,
                   help="base library checkout (default: PATINA_MANIFOLD_BASE)")
    c.add_argument("--jobs", type=int, default=12, help="cases run at once (default 12)")
    c.add_argument("--work", help="folder for the work folder (default target/oracle)")
    c.add_argument("--keep", action="store_true", help="keep the work folder")
    c.add_argument("--only", action="append", help="only cases whose label starts with this")
    c.set_defaults(fn=capture)

    d = sub.add_parser("compare", help="print what differs; exit 1 if anything does")
    d.add_argument("baseline")
    d.add_argument("new")
    d.set_defaults(fn=compare)

    ls = sub.add_parser("list", help="list the cases")
    ls.add_argument("--base", default=base_default, required=base_default is None)
    ls.set_defaults(fn=list_cases)

    args = p.parse_args()
    return args.fn(args)


if __name__ == "__main__":
    sys.exit(main())
