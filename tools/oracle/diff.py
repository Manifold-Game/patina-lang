"""Comparing two oracle records: what differs, by case, for reading."""

from __future__ import annotations

import difflib


def render_diag(d: dict) -> list[str]:
    """A diagnostic as lines: its place, code and message, then what it carries."""
    width = f"+{d['width']}" if d.get("width") is not None else ""
    head = f"{d['severity']}[{d['code']}] {d['file']}:{d['line']}:{d['col']}{width}: {d['message']}"
    out = [head]
    if d.get("source") is not None:
        out.append(f"    | {d['source']}")
    out += [f"    = note: {n}" for n in d.get("notes", [])]
    out += [f"    = help: {h}" for h in d.get("help", [])]
    out += [f"    = fix: {f}" for f in d.get("fixes", [])]
    out += [f"    ? {o}" for o in d.get("other", [])]
    return out


def line_diff(old: list[str], new: list[str]) -> list[str]:
    """The lines that differ, `-` old and `+` new, without context."""
    out = []
    for line in difflib.unified_diff(old, new, lineterm="", n=0):
        if line.startswith(("---", "+++", "@@")):
            continue
        out.append(line)
    return out


def writes_diff(old: dict, new: dict) -> list[str]:
    out = []
    for path in sorted(set(old) | set(new)):
        a, b = old.get(path), new.get(path)
        if a == b:
            continue
        if a is None:
            out.append(f"+ {path} {short(b)}")
        elif b is None:
            out.append(f"- {path} {short(a)}")
        else:
            out.append(f"~ {path} {short(a)} -> {short(b)}")
    return out


def short(w: dict) -> str:
    if w.get("removed"):
        return "(removed)"
    return f"{w['sha256'][:12]} ({w['size']} bytes)"


def run_diff(name: str, old: dict, new: dict) -> list[str]:
    """What differs in one run (`check` or `build`) of a case."""
    out = []
    if old.get("exit") != new.get("exit"):
        out.append(f"  {name}: exit {old.get('exit')} -> {new.get('exit')}")
    diags = line_diff(
        [l for d in old.get("diagnostics", []) for l in render_diag(d)],
        [l for d in new.get("diagnostics", []) for l in render_diag(d)],
    )
    if diags:
        out.append(f"  {name}: diagnostics")
        out += [f"    {l}" for l in diags]
    elif old.get("diagnostics") != new.get("diagnostics"):
        # Equal as rendered, different as read: say so rather than hide it.
        out.append(f"  {name}: diagnostics differ in a field the rendering leaves out")
    for key in ("notes", "stdout"):
        lines = line_diff(old.get(key, []), new.get(key, []))
        if lines:
            out.append(f"  {name}: {key}")
            out += [f"    {l}" for l in lines]
    w = writes_diff(old.get("writes", {}), new.get("writes", {}))
    if w:
        out.append(f"  {name}: files written")
        out += [f"    {l}" for l in w]
    return out


def compare_records(old: dict, new: dict) -> tuple[list[str], bool]:
    """Every difference between two records, grouped by case, and whether there is
    any. The repository commit is expected to differ and is only said; a different
    engine or base checkout is a difference, since every output can follow from it."""
    lines: list[str] = []
    differs = False
    oi, ni = old.get("inputs", {}), new.get("inputs", {})
    if oi.get("repo") != ni.get("repo"):
        lines.append(f"repo: {oi.get('repo')} -> {ni.get('repo')}")
    for key in ("engine", "base"):
        if oi.get(key) != ni.get(key):
            lines.append(f"INPUT {key}: {oi.get(key)} -> {ni.get(key)} (the records are not comparable)")
            differs = True
    if old.get("format") != new.get("format"):
        lines.append(f"INPUT format: {old.get('format')} -> {new.get('format')}")
        differs = True
    oc, nc = old.get("cases", {}), new.get("cases", {})
    changed = 0
    for label in sorted(set(oc) | set(nc)):
        a, b = oc.get(label), nc.get(label)
        if a == b:
            continue
        changed += 1
        lines.append(f"== {label}")
        if a is None:
            lines.append("  new case (not in the baseline)")
            continue
        if b is None:
            lines.append("  missing (in the baseline, not captured now)")
            continue
        if a.get("input") != b.get("input"):
            lines.append("  its input changed (a source or the tool's writing of it)")
        if a.get("with") != b.get("with"):
            lines.append(f"  with: {a.get('with')} -> {b.get('with')}")
        for run in ("check", "build"):
            lines += run_diff(run, a.get(run, {}), b.get(run, {}))
    differs = differs or changed > 0
    lines.append(
        f"oracle: {changed} of {len(set(oc) | set(nc))} cases differ"
        if changed
        else f"oracle: no difference in {len(nc)} cases"
    )
    return lines, differs
