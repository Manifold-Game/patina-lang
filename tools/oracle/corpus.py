"""The conformance and example folders, written out as mod folders the CLI builds.

A folder of `conformance/` or `examples/scripts/` is not a mod folder: the conformance
ladder (`crates/patina-corpus/src/ladder.rs`) compiles it through the database, with
assets it assembles. The oracle drives the `patina` command line instead, so it writes
each folder out as the mods the ladder makes of it, as close to the ladder as a mod
folder can say:

- **Mods.** A folder whose `mod.toml` sketches several `[mod]`s is that many mods: a
  script `<mod>__<name>.pta` is `<mod>`'s, the others the first's. Otherwise the folder
  is one mod, `ladder`, in the namespace `game`. Each mod is built `--with` the mods of
  the folder it lists under `[dependencies]`.
- **Alternatives.** A script that declares a component another script of its mod
  declares too is also built in a mod of its own, with the scripts that declare none
  of its components (the ladder's `mod_for`).
- **Mistakes.** Each `mistakes/` file is built in its mod in place of the scripts that
  declare its components (a `.pta`), or of the data file whose first `id` it shares (a
  `.ron`), as the ladder places it.
- **Assets.** `examples/assets.txt` and the folder's own `assets.txt` are the mod's
  `assets.txt`. `*.block.ron` files are the mod's block definitions (listed in
  `data/declarations/blocks.ron`, under `assets/blocks/`). `*.brain.ron` and
  `*.memories.ron` are its brain files (`data/brains/`, `data/memories/`).
  `<stem>.<kind>.ron` is `data/<kind>s/<stem>.ron` in the first mod.
- **Permissions.** The ladder reads no `mod.toml`, so each mod asks for every
  permission node the compiler can ask for (`PERMISSIONS`).
- **Base.** Every mod depends on every base pack (`[deps]`, and `--with` each). The
  ladder gives the base library's surfaces only to conformance folders and the example
  folders in its `ON_BASE`, though it gives every folder the packs' assets; a mod folder
  cannot take a pack's assets without the pack, so here every folder has both.

Where this differs from the ladder it is still deterministic: the oracle compares a
build with the same build, never with the ladder's report. Components a script
declares are found by a pattern (`component`, `block`, `item`, `brush` and
`gizmo for` at the start of a line), not by the parser, so the tool needs no compiler.
`compare/` scripts (options a decision rejected) and the decision fragments (which are
not whole files) are not compiled.
"""

from __future__ import annotations

import re
from dataclasses import dataclass
from pathlib import Path

from units import Unit, version_req

# Every permission node the compiler can ask a mod for (the prelude's `needs`, a
# block's properties, and an edit as a player): the ladder checks no `mod.toml`, so a
# folder written out asks for them all. Fixed here, not read from the compiler's
# sources, so that what the oracle compiles does not move when those sources do.
PERMISSIONS = [
    "build.act-as-player",
    "build.edit",
    "build.state",
    "entity.movement",
    "entity.others",
    "entity.spawn",
    "entity.teleport",
    "gameplay.presentation",
    "item.edit",
    "item.give",
    "world.manage",
    "world.set-time",
]

DECLARES = re.compile(r"^(?:pub\s+)?(?:component|block|item|brush)\s+([A-Za-z_]\w*)", re.M)
GIZMO = re.compile(r"^(?:pub\s+)?gizmo\s+for\s+([A-Za-z_]\w*)", re.M)
FIRST_ID = re.compile(r'\bid\s*:\s*"([^"]*)"')


def components_of(src: str) -> set[str]:
    """The components, blocks, item kinds and brushes a script declares, and its
    gizmos (`gizmo for Hinge`)."""
    return set(DECLARES.findall(src)) | {f"gizmo for {n}" for n in GIZMO.findall(src)}


def first_id(text: str) -> str | None:
    """The first `id: "…"` of a data file: what a `.ron` mistake is matched by."""
    m = FIRST_ID.search(text)
    return m.group(1) if m else None


@dataclass
class Sketched:
    """One mod of a folder: its id, version, the ids it depends on, and its scripts."""

    id: str
    version: str
    deps: list[str]
    held: list[str]


def sketched_mods(toml: str) -> list[tuple[str, str, list[str]]]:
    """The `[mod]`s a sketch `mod.toml` writes one after another: id, version, and
    the keys of the `[dependencies]` after it."""
    out: list[list] = []
    section = ""
    for raw in toml.splitlines():
        line = raw.split("#", 1)[0].strip()
        if line.startswith("["):
            section = line.strip("[]").strip()
            if section == "mod":
                out.append(["", "0.1.0", []])
            continue
        if "=" not in line or not out:
            continue
        key, value = (s.strip() for s in line.split("=", 1))
        value = value.strip('"')
        if section == "mod" and key == "id":
            out[-1][0] = value
        elif section == "mod" and key == "version":
            out[-1][1] = value
        elif section == "dependencies":
            out[-1][2].append(key.strip('"'))
    return [(i, v, d) for i, v, d in out if i]


def mods_of(toml: str | None, names: list[str]) -> list[Sketched]:
    """A folder's mods, each after the mods it depends on (the ladder's `mods_of`)."""
    sketched = sketched_mods(toml) if toml else []
    if not sketched:
        return [Sketched("ladder", "0.1.0", [], list(names))]
    first = sketched[0][0]
    mods = [Sketched(i, v, list(d), []) for i, v, d in sketched]
    for name in names:
        owner = name.split("__", 1)[0] if "__" in name else first
        found = next((m for m in mods if m.id == owner), None)
        if found is None:
            found = Sketched(owner, "0.1.0", [], [])
            mods.append(found)
        found.held.append(name)
    ordered: list[Sketched] = []
    while mods:
        ready = next(
            (k for k, m in enumerate(mods) if all(d not in [o.id for o in mods] for d in m.deps)),
            0,
        )
        ordered.append(mods.pop(ready))
    return ordered


def owner_of(name: str, first: str) -> str:
    """The mod a folder's file belongs to: `<mod>__…` is `<mod>`'s, others the first's."""
    return name.split("__", 1)[0] if "__" in name else first


def data_kind(name: str) -> tuple[str, str] | None:
    """`harvest.quest.ron` as (`harvest`, `quest`); none for blocks and brain files."""
    if not name.endswith(".ron"):
        return None
    stem, _, kind = name[: -len(".ron")].rpartition(".")
    if not stem or kind in ("block", "brain", "memories"):
        return None
    return stem, kind


class Folder:
    """One conformance or example folder, read once."""

    def __init__(self, repo: Path, rel: str, catalog: bytes):
        self.rel = rel
        self.dir = repo / rel
        self.scripts = sorted(p.name for p in self.dir.glob("*.pta"))
        self.text = {n: (self.dir / n).read_bytes() for n in self.scripts}
        mistakes = self.dir / "mistakes"
        self.mistakes = sorted(
            p.name for p in mistakes.glob("*") if p.suffix in (".pta", ".ron")
        ) if mistakes.is_dir() else []
        toml = self.dir / "mod.toml"
        self.mods = mods_of(toml.read_text(encoding="utf-8") if toml.is_file() else None, self.scripts)
        self.first = self.mods[0].id
        own_assets = self.dir / "assets.txt"
        self.assets = catalog + (b"\n" + own_assets.read_bytes() if own_assets.is_file() else b"")
        ron = sorted(p.name for p in self.dir.glob("*.ron"))
        self.blocks = [n for n in ron if n.endswith(".block.ron")]
        self.brains = [n for n in ron if n.endswith(".brain.ron") or n.endswith(".memories.ron")]
        self.data = [n for n in ron if data_kind(n)]
        self.ron = {n: (self.dir / n).read_bytes() for n in ron}

    def label(self, mod: Sketched) -> str:
        return self.rel if len(self.mods) == 1 else f"{self.rel}#{mod.id}"

    def comps(self, name: str) -> set[str]:
        return components_of(self.text[name].decode("utf-8", "replace"))


def mod_files(
    folder: Folder,
    mod: Sketched,
    scripts: dict[str, bytes],
    base: list[tuple[str, str]],
    swap: dict[str, bytes] | None = None,
) -> dict[str, bytes]:
    """The mod folder of `mod` holding `scripts` (by name), with the folder's assets,
    and its data files, `swap` replacing a data file by its name in the folder."""
    swap = swap or {}
    ron = {**folder.ron, **swap}
    folder_ids = {m.id: m for m in folder.mods}
    lines = [
        "[package]",
        f'id = "{mod.id}"',
        f'name = "{mod.id}"',
        f'version = "{mod.version}"',
        'sdk = "0.2"',
        'side = "both"',
        'kind = "game-module"',
        f'wasm = "{mod.id.replace("-", "_")}.component.wasm"',
        "data_format = 1",
    ]
    if mod.id == "ladder":
        lines.append('namespace = "game"')
    lines += ["", "[deps]"]
    lines += [f'{pid} = "{req}"' for pid, req in base]
    for d in mod.deps:
        if d in folder_ids and d not in (mod.id, "base"):
            lines.append(f'{d} = "{version_req(folder_ids[d].version)}"')
    lines += ["", "[permissions]", "uses = [" + ", ".join(f'"{n}"' for n in PERMISSIONS) + "]"]
    lines += ["", "[runtime]", 'memory = "scratch"', ""]
    files = {"mod.toml": "\n".join(lines).encode("utf-8"), "assets.txt": folder.assets}
    for name, text in scripts.items():
        files[f"scripts/{name}"] = text
    blocks = [n for n in folder.blocks if owner_of(n, folder.first) == mod.id]
    if blocks:
        listed = ",\n".join(f'    "blocks/{n}"' for n in blocks)
        files["data/declarations/blocks.ron"] = f"[\n{listed},\n]\n".encode("utf-8")
        for n in blocks:
            files[f"assets/blocks/{n}"] = ron[n]
    for n in folder.brains:
        if owner_of(n, folder.first) != mod.id:
            continue
        sub = "brains" if n.endswith(".brain.ron") else "memories"
        stem = n.split(".", 1)[0]
        files[f"data/{sub}/{stem}.ron"] = ron[n]
    if mod.id == folder.first:
        for n in folder.data:
            stem, kind = data_kind(n)
            files[f"data/{kind}s/{stem}.ron"] = ron[n]
    return files


def folder_units(folder: Folder, base_labels: list[str], base: list[tuple[str, str]]) -> list[Unit]:
    """A folder's units: each mod whole, each alternative, each mistake."""
    units: list[Unit] = []
    kind = folder.rel.split("/", 1)[0]

    def deps_of(mod: Sketched) -> list[str]:
        # The base packs, then the folder's mods it needs, transitively, in the
        # folder's order (each after what it needs). A dependency on `base` is the
        # base library, as the ladder reads it on base.
        by_id = {m.id: m for m in folder.mods}
        need: set[str] = set()
        stack = [d for d in mod.deps if d in by_id and d != "base"]
        while stack:
            d = stack.pop()
            if d in need or d == mod.id:
                continue
            need.add(d)
            stack.extend(x for x in by_id[d].deps if x in by_id and x != "base")
        return base_labels + [folder.label(m) for m in folder.mods if m.id in need]

    def unit(label: str, mod: Sketched, make) -> Unit:
        return Unit(label=label, kind=kind, folder=mod.id, files=make, deps=deps_of(mod))

    for mod in folder.mods:
        held = {n: folder.text[n] for n in mod.held}
        units.append(unit(folder.label(mod), mod, lambda m=mod, h=held: mod_files(folder, m, h, base)))
        for name in mod.held:
            declares = folder.comps(name)
            alone = {
                k: folder.text[k]
                for k in mod.held
                if k == name or not (folder.comps(k) & declares)
            }
            if len(alone) != len(mod.held):
                units.append(
                    unit(
                        f"{folder.label(mod)}~{name}",
                        mod,
                        lambda m=mod, a=alone: mod_files(folder, m, a, base),
                    )
                )
    for name in folder.mistakes:
        units.append(mistake_unit(folder, name, base, unit))
    return units


def mistake_unit(folder: Folder, name: str, base, unit) -> Unit:
    """A mistake built in its mod, in place of what it stands for (the ladder's rung 3)."""
    src = (folder.dir / "mistakes" / name).read_bytes()
    text = src.decode("utf-8", "replace")
    in_data = name.endswith(".ron")
    swap: dict[str, bytes] = {}
    owner: Sketched | None = None
    if in_data:
        key = first_id(text)
        for m in folder.mods:
            hit = next(
                (b for b in folder.brains
                 if owner_of(b, folder.first) == m.id
                 and first_id(folder.ron[b].decode("utf-8", "replace")) == key),
                None,
            )
            if hit:
                owner, swap = m, {hit: src}
                break
        if owner is None:
            hit = next(
                (d for d in folder.data if first_id(folder.ron[d].decode("utf-8", "replace")) == key),
                None,
            )
            if hit:
                swap = {hit: src}
    declares = components_of(text)

    def shares(n: str) -> bool:
        return bool(folder.comps(n) & declares)

    if owner is None:
        owner = next((m for m in folder.mods if any(shares(n) for n in m.held)), None)
    if owner is None:
        owner = folder.mods[0]
    scripts = {n: folder.text[n] for n in owner.held if in_data or not shares(n)}
    if not in_data:
        scripts["mistake.pta"] = src
    return unit(
        f"{folder.rel}/mistakes/{name}",
        owner,
        lambda: mod_files(folder, owner, scripts, base, swap),
    )


def corpus_units(repo: Path, base_labels: list[str], base: list[tuple[str, str]]) -> list[Unit]:
    """Every conformance and example folder's units, in folder order.

    `base_labels` are the base packs' unit labels, in the order they are passed with
    `--with`; `base` their ids and the version each is asked for.
    """
    catalog = (repo / "examples/assets.txt").read_bytes()
    roots = [repo / "examples/scripts", repo / "conformance"]
    units: list[Unit] = []
    for root in roots:
        for d in sorted(p for p in root.iterdir() if p.is_dir()):
            # The core's own cases are the toy host's (`patina-toy`), not Manifold's.
            if d == repo / "conformance/core":
                continue
            folder = Folder(repo, d.relative_to(repo).as_posix(), catalog)
            if not folder.scripts and not folder.mistakes:
                continue
            units.extend(folder_units(folder, base_labels, base))
    return units
