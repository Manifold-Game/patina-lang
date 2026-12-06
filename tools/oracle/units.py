"""What the oracle compiles: units, the mod folders it writes, and the real ones.

A *unit* is one mod folder, as a map of relative path to bytes, plus the units it is
built `--with` (its dependencies, transitively, each before what needs it). A unit is a
*case* when the oracle checks and builds it; a unit that is only a dependency is written
once into the shared folder and never built.

This module knows the real mod folders: `tests/mods/*`, the base library's packs, and
the mods `e2e/` builds. `corpus.py` knows the conformance and example folders, which are
not mod folders and are written out as mods.
"""

from __future__ import annotations

import re
import subprocess
import tomllib
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable


@dataclass
class Unit:
    """One mod folder the oracle can write.

    `label` is stable and names the unit in the record (`mods/patina-door`).
    `folder` is the folder's own name, kept when it is written. `files` gives its
    contents lazily. `deps` are the labels of the units it is built `--with`, in the
    order they are passed. `case` says whether the oracle checks and builds it.
    """

    label: str
    kind: str
    folder: str
    files: Callable[[], dict[str, bytes]]
    deps: list[str] = field(default_factory=list)
    case: bool = True


def tracked_files(repo: Path, under: str) -> list[str]:
    """The files git tracks under `under` (a path relative to `repo`), sorted.

    Only tracked files are copied: a build left in a checkout (a component, a ledger)
    would change what the next build compares against.
    """
    out = subprocess.run(
        ["git", "-C", str(repo), "ls-files", "-z", "--", under],
        check=True,
        capture_output=True,
    ).stdout.decode("utf-8")
    return sorted(p for p in out.split("\0") if p)


def folder_files(repo: Path, rel: str) -> Callable[[], dict[str, bytes]]:
    """A reader of the tracked files of the folder `rel` of `repo`, by path in it."""

    def read() -> dict[str, bytes]:
        prefix = rel.rstrip("/") + "/"
        return {
            p[len(prefix):]: (repo / p).read_bytes()
            for p in tracked_files(repo, rel)
            if p.startswith(prefix)
        }

    return read


def read_mod_toml(text: str) -> dict:
    """A `mod.toml` as TOML; an empty table when it does not parse."""
    try:
        return tomllib.loads(text)
    except tomllib.TOMLDecodeError:
        return {}


def required_deps(toml: dict) -> list[str]:
    """The ids `[deps]` requires: each whose value is a version, or a table without
    `optional = true` (as `e2e/manifold/tests/support` reads them)."""
    deps = toml.get("deps", {})
    return [
        k
        for k, v in deps.items()
        if not (isinstance(v, dict) and v.get("optional") is True)
    ]


def version_req(version: str) -> str:
    """What a dependent asks of a mod at `version`: its minor, `^0.2` of `0.2.1`."""
    parts = (version or "0.1.0").split(".")
    return f"^{parts[0]}.{parts[1] if len(parts) > 1 else '0'}"


@dataclass
class Real:
    """A real mod folder: its unit label, id, version and required dependency ids."""

    label: str
    kind: str
    repo: Path
    rel: str
    id: str
    version: str
    needs: list[str]
    has_scripts: bool


def real_folder(label: str, kind: str, repo: Path, rel: str) -> Real | None:
    """The mod folder `rel` of `repo`, or none when it has no `mod.toml`."""
    toml_path = repo / rel / "mod.toml"
    if not toml_path.is_file():
        return None
    toml = read_mod_toml(toml_path.read_text(encoding="utf-8"))
    package = toml.get("package", {})
    scripts = repo / rel / "scripts"
    return Real(
        label=label,
        kind=kind,
        repo=repo,
        rel=rel,
        id=package.get("id", Path(rel).name),
        version=package.get("version", "0.1.0"),
        needs=required_deps(toml),
        has_scripts=scripts.is_dir() and any(scripts.rglob("*.pta")),
    )


def ordered_deps(start: list[str], needs: Callable[[str], list[str]]) -> list[str]:
    """`start` and everything it needs, each once, each after what it needs; ties in
    the order met, which is sorted, so the order is stable."""
    out: list[str] = []

    def visit(x: str) -> None:
        if x in out:
            return
        for d in sorted(needs(x)):
            visit(d)
        out.append(x)

    for s in sorted(start):
        visit(s)
    return out


def base_packs(base: Path) -> list[Real]:
    """The base library's packs: every `base-*` folder of `base` with a `mod.toml`."""
    packs = []
    for d in sorted(p for p in base.iterdir() if p.is_dir() and p.name.startswith("base-")):
        r = real_folder(f"base/{d.name}", "base", base, d.name)
        if r is not None:
            packs.append(r)
    return packs


def real_units(repo: Path, base: Path) -> tuple[list[Unit], dict[str, str]]:
    """The real mod folders as units, and each mod id's unit label (for `[deps]`).

    Cases: every `tests/mods/*` mod, every base pack with scripts, and the mod
    `e2e/browser/overflow` builds. Each is built `--with` what its `[deps]` require,
    transitively, found by id among the test mods and the base packs.
    """
    reals: list[Real] = []
    for d in sorted((repo / "tests/mods").iterdir()):
        r = real_folder(f"mods/{d.name}", "mods", repo, f"tests/mods/{d.name}")
        if r is not None:
            reals.append(r)
    reals.extend(base_packs(base))
    overflow = real_folder(
        "e2e/browser/overflow/patina-overflow",
        "e2e",
        repo,
        "e2e/browser/overflow/patina-overflow",
    )
    if overflow is not None:
        reals.append(overflow)

    by_id: dict[str, Real] = {}
    for r in reals:
        # A test mod and a base pack never share an id; the first wins if they do.
        by_id.setdefault(r.id, r)
    label_of_id = {i: r.label for i, r in by_id.items()}
    by_label = {r.label: r for r in reals}

    def needs(label: str) -> list[str]:
        return [label_of_id[i] for i in by_label[label].needs if i in label_of_id]

    units = []
    for r in reals:
        deps = [d for d in ordered_deps([r.label], needs) if d != r.label]
        # A data pack with no scripts is still a case among the test mods (the CLI says
        # what it says of one); among base packs only the code packs are, as the
        # ladder builds them.
        case = r.kind != "base" or r.has_scripts
        units.append(
            Unit(
                label=r.label,
                kind=r.kind,
                folder=Path(r.rel).name,
                files=folder_files(r.repo, r.rel),
                deps=deps,
                case=case,
            )
        )
    return units, label_of_id


def e2e_units(repo: Path, by_label: dict[str, Unit]) -> list[Unit]:
    """The mods `e2e/manifold` assembles from sources of its own, as its tests write
    them: the three `kept_unloaded` mods (`kept_unloaded.rs`) and the auction with its
    load bench (`auction_load.rs`). Sources assembled in Rust code are not covered."""
    units = []
    tests = repo / "e2e/manifold/tests"

    def a_mod(mod_id: str, deps: str, script: bytes, extra: dict[str, bytes]) -> Callable[[], dict[str, bytes]]:
        def read() -> dict[str, bytes]:
            toml = (
                "[package]\n"
                f'id = "{mod_id}"\n'
                f'name = "{mod_id}"\n'
                f'display_name = "{mod_id}"\n'
                'version = "0.1.0"\n'
                'sdk = "0.2"\n'
                'side = "both"\n'
                'kind = "game-module"\n'
                f'wasm = "{mod_id.replace("-", "_")}.component.wasm"\n'
                "data_format = 1\n"
                "\n"
                "[deps]\n"
                f"{deps}"
                "[runtime]\n"
                'memory = "scratch"\n'
            )
            files = {"mod.toml": toml.encode("utf-8"), "scripts/main.pta": script}
            files.update(extra)
            return files

        return read

    heater, coal, keeper = "patina-kept-heater", "patina-kept-coal", "patina-kept-keeper"
    kept = tests / "kept_unloaded"
    if kept.is_dir():
        dep = f'{heater} = "^0.1"\n'
        world = (
            "ScopeComponents(\n"
            f'    id: "{keeper}:world",\n'
            "    scope: World,\n"
            f'    components: ["{keeper}:keep"],\n'
            ")\n"
        ).encode("utf-8")
        heater_label = f"e2e/kept_unloaded/{heater}"
        units.append(
            Unit(heater_label, "e2e", heater, a_mod(heater, "", (kept / "heater.pta").read_bytes(), {}))
        )
        units.append(
            Unit(
                f"e2e/kept_unloaded/{coal}",
                "e2e",
                coal,
                a_mod(coal, dep, (kept / "coal.pta").read_bytes(), {}),
                deps=[heater_label],
            )
        )
        units.append(
            Unit(
                f"e2e/kept_unloaded/{keeper}",
                "e2e",
                keeper,
                a_mod(
                    keeper,
                    dep,
                    (kept / "keeper.pta").read_bytes(),
                    {"data/scope_components/world.ron": world},
                ),
                deps=[heater_label],
            )
        )

    bench = tests / "auction_load_bench.pta"
    auction = by_label.get("mods/patina-auction")
    if bench.is_file() and auction is not None:
        def with_bench(files=auction.files) -> dict[str, bytes]:
            out = dict(files())
            out["scripts/auction_load_bench.pta"] = bench.read_bytes()
            return out

        units.append(
            Unit(
                "e2e/auction_load_bench",
                "e2e",
                auction.folder,
                with_bench,
                deps=list(auction.deps),
            )
        )
    return units


SAFE = re.compile(r"[^A-Za-z0-9._-]+")


def safe_name(label: str) -> str:
    """A label as one folder name: stable, so the paths a build prints are too."""
    return SAFE.sub("_", label).strip("_")
