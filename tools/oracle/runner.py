"""Running the `patina` command line on one case, and reading what it says.

A case is written into a folder of its own and checked, then built, there: `patina
check <folder> --engine <engine> --with <dep>...`, then `patina build` with the same
arguments. Its dependencies are written once into a shared folder that no case builds.

What a run records:

- `exit`: the process's exit code;
- `diagnostics`: each diagnostic the CLI prints, read from its text (it has no
  machine-readable mode): severity, code, message, `file`, `line`, `col`, the caret's
  `width` on that line, the source line shown, and its notes, help and fixes;
- `notes`: the driver's own lines (`patina: …`), the summary among them;
- `stdout`: what it printed to stdout other than the summary;
- `writes`: every file the run wrote or changed in its folder, by path, with its
  sha256 and size, and every file it removed. For `build` these are its outputs: the
  component, `contract.toml`, the text catalogue and anything else it writes.

Normalised, and nothing else (see README.md):

- the work folder's absolute path (`$WORK`) and the engine checkout's (`$ENGINE`),
  wherever a line names them: they change from one capture to the next;
- the milliseconds in `read in N ms` (the host bundle line) and `built <id> in N ms`
  (the summary): wall-clock times.
"""

from __future__ import annotations

import hashlib
import os
import re
import shutil
import subprocess
from pathlib import Path

from units import Unit, safe_name

HEADER = re.compile(r"^(error|warning)\[([^\]]+)\]: (.*)$")
AT = re.compile(r"^  --> (.*):(\d+):(\d+)$")
GUTTER_NOTE = re.compile(r"^ *= (note|help|fix): (.*)$")
SOURCE = re.compile(r"^(\d+) \| ?(.*)$")
CARET = re.compile(r"^ * \| ( *)(\^+)$")
BLANK_GUTTER = re.compile(r"^ * \|$")
READ_MS = re.compile(r"^(patina: host bundle from .*) read in \d+ ms$")
BUILT_MS = re.compile(r"^(patina: built \S+) in \d+ ms ")


def write_tree(dest: Path, files: dict[str, bytes]) -> None:
    """Write `files` under `dest`, which must not exist yet."""
    for rel, data in sorted(files.items()):
        p = dest / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_bytes(data)


def snapshot(root: Path) -> dict[str, tuple[str, int]]:
    """Every file under `root`: its path (with `/`), sha256 and size."""
    out = {}
    for p in sorted(root.rglob("*")):
        if p.is_file():
            data = p.read_bytes()
            out[p.relative_to(root).as_posix()] = (hashlib.sha256(data).hexdigest(), len(data))
    return out


def writes(before: dict, after: dict) -> dict[str, dict]:
    """What changed between two snapshots: each file written or changed, and each
    removed (`removed: true`)."""
    out = {}
    for rel, (digest, size) in after.items():
        if before.get(rel) != (digest, size):
            out[rel] = {"sha256": digest, "size": size}
    for rel in before:
        if rel not in after:
            out[rel] = {"removed": True}
    return out


class Normaliser:
    """Replaces exactly the run-dependent parts of a line (module docstring)."""

    def __init__(self, work: Path, engine: Path):
        self.paths = []
        for root, name in ((work, "$WORK"), (engine, "$ENGINE")):
            text = str(root)
            for spelling in {text, text.replace("\\", "/"), text.replace("/", "\\")}:
                self.paths.append((spelling, name))
        # Longest first, so a path inside another is replaced as itself.
        self.paths.sort(key=lambda p: -len(p[0]))

    def line(self, line: str) -> str:
        for spelling, name in self.paths:
            line = line.replace(spelling, name)
        line = READ_MS.sub(r"\1 read in <ms> ms", line)
        line = BUILT_MS.sub(r"\1 in <ms> ms ", line)
        return line


def parse_stderr(lines: list[str]) -> tuple[list[dict], list[str]]:
    """The diagnostics the CLI printed, and its other lines (the driver's notes).

    A diagnostic is its header (`error[P0301]: message`), its place (`  --> f:l:c`),
    the source line and caret, then `= note:`, `= help:` and `= fix:` lines. A message
    that runs over several lines keeps them. A line the reader does not know inside a
    diagnostic is kept in its `other`, so nothing printed is dropped.
    """
    diags: list[dict] = []
    notes: list[str] = []
    current: dict | None = None
    for line in lines:
        m = HEADER.match(line)
        if m:
            current = {
                "severity": m.group(1),
                "code": m.group(2),
                "message": m.group(3),
                "file": None,
                "line": None,
                "col": None,
                "width": None,
                "source": None,
                "notes": [],
                "help": [],
                "fixes": [],
                "other": [],
            }
            diags.append(current)
            continue
        if line == "" and (current is None or current["file"] is not None):
            # The blank line that ends each diagnostic.
            continue
        if current is None or line.startswith("patina: "):
            current = None
            notes.append(line)
            continue
        if current["file"] is None:
            at = AT.match(line)
            if at:
                current["file"], current["line"], current["col"] = (
                    at.group(1),
                    int(at.group(2)),
                    int(at.group(3)),
                )
            else:
                # A message of several lines.
                current["message"] += "\n" + line
            continue
        g = GUTTER_NOTE.match(line)
        if g:
            key = {"note": "notes", "help": "help", "fix": "fixes"}[g.group(1)]
            current[key].append(g.group(2))
            continue
        s = SOURCE.match(line)
        if s and current["source"] is None and int(s.group(1)) == current["line"]:
            current["source"] = s.group(2)
            continue
        c = CARET.match(line)
        if c and current["width"] is None:
            current["width"] = len(c.group(2))
            continue
        if BLANK_GUTTER.match(line):
            continue
        current["other"].append(line)
    return diags, notes


def run_cli(patina: Path, cmd: str, folder: Path, engine: Path, with_dirs: list[Path], norm: Normaliser) -> dict:
    """Run `patina <cmd>` on `folder` and read what it says (module docstring)."""
    args = [str(patina), cmd, folder.as_posix(), "--engine", engine.as_posix()]
    for w in with_dirs:
        args += ["--with", w.as_posix()]
    env = dict(os.environ)
    # The engine is named on the command line; nothing else chooses it.
    env.pop("PATINA_MANIFOLD_ENGINE", None)
    env["MANIFOLD_MUTE"] = "1"
    before = snapshot(folder)
    proc = subprocess.run(args, capture_output=True, env=env, timeout=600)
    after = snapshot(folder)
    stderr = [norm.line(l) for l in proc.stderr.decode("utf-8", "replace").splitlines()]
    stdout = [norm.line(l) for l in proc.stdout.decode("utf-8", "replace").splitlines()]
    diags, notes = parse_stderr(stderr)
    # The summary of a build that compiled is on stdout: a note like the others.
    out_notes = notes + [l for l in stdout if l.startswith("patina: ")]
    return {
        "exit": proc.returncode,
        "diagnostics": diags,
        "notes": out_notes,
        "stdout": [l for l in stdout if not l.startswith("patina: ")],
        "writes": writes(before, after),
    }


def input_digest(files: dict[str, bytes]) -> str:
    """One sha256 over a unit's files: whether a later capture compiled the same input."""
    h = hashlib.sha256()
    for rel, data in sorted(files.items()):
        h.update(rel.encode("utf-8") + b"\0" + hashlib.sha256(data).digest())
    return h.hexdigest()


class Workspace:
    """The capture's work folder: `shared/` for dependencies, `run/` for cases."""

    def __init__(self, root: Path, units: dict[str, Unit]):
        self.root = root
        self.units = units
        self.shared: dict[str, Path] = {}
        self.digests: dict[str, str] = {}

    def files(self, label: str) -> dict[str, bytes]:
        files = self.units[label].files()
        self.digests[label] = input_digest(files)
        return files

    def write_shared(self) -> None:
        """Write every unit some case depends on, once, before any case runs."""
        needed = sorted({d for u in self.units.values() if u.case for d in u.deps})
        for label in needed:
            unit = self.units[label]
            dest = self.root / "shared" / safe_name(label) / unit.folder
            write_tree(dest, self.files(label))
            self.shared[label] = dest
        self.shared_snapshot = {l: snapshot(p) for l, p in self.shared.items()}

    def shared_changed(self) -> list[str]:
        """The shared folders a run wrote into: none, or the capture is not sound."""
        return [l for l, p in self.shared.items() if snapshot(p) != self.shared_snapshot[l]]

    def run_case(self, label: str, patina: Path, engine: Path, norm: Normaliser) -> dict:
        unit = self.units[label]
        folder = self.root / "run" / safe_name(label) / unit.folder
        files = self.files(label)
        write_tree(folder, files)
        with_dirs = [self.shared[d] for d in unit.deps]
        record = {
            "kind": unit.kind,
            "with": list(unit.deps),
            "input": self.digests[label],
            "deps_input": {d: self.digests[d] for d in unit.deps},
        }
        record["check"] = run_cli(patina, "check", folder, engine, with_dirs, norm)
        record["build"] = run_cli(patina, "build", folder, engine, with_dirs, norm)
        shutil.rmtree(folder.parent, ignore_errors=True)
        return record
