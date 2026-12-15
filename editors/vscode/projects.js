// Which project, and so which host, a Patina file belongs to; and whether a `patina`
// is Manifold's. Plain Node, with no `vscode`, so tests/projects.js runs it directly.

'use strict';

const fs = require('fs');
const path = require('path');

/** The host whose `patina` serves a folder with a `mod.toml`. */
const MANIFOLD = 'manifold';
/** The host of a `patina.toml` that names none. */
const TOY = 'toy';

/**
 * `[package]`'s `host` in a `patina.toml`'s text, unquoted (single or double quotes),
 * or undefined when it names none. Read as the toy's `patina` reads it.
 */
function hostOf(text) {
  let inPackage = false;
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    if (line.startsWith('[')) {
      inPackage = /^\[\s*package\s*\]/.test(line);
      continue;
    }
    if (!inPackage) {
      continue;
    }
    const m = /^host\s*=\s*(?:"([^"]*)"|'([^']*)')/.exec(line);
    if (m) {
      const host = (m[1] ?? m[2]).trim();
      return host || undefined;
    }
  }
  return undefined;
}

/**
 * The host of the project whose manifest is `file` (a `mod.toml` or a `patina.toml`):
 * `manifold` for a `mod.toml`; for a `patina.toml`, its `host`, else `toy`.
 */
function hostOfManifest(file) {
  if (path.basename(file).toLowerCase() === 'mod.toml') {
    return MANIFOLD;
  }
  let text = '';
  try {
    text = fs.readFileSync(file, 'utf8');
  } catch {
    // Unreadable: as one that names no host.
  }
  return hostOf(text) || TOY;
}

/**
 * The project whose folder is `dir`, with its host, when `dir` holds a `mod.toml` or a
 * `patina.toml`; a folder holding both is a Manifold mod. Else undefined.
 */
function projectAt(dir) {
  for (const name of ['mod.toml', 'patina.toml']) {
    const manifest = path.join(dir, name);
    let found = false;
    try {
      found = fs.statSync(manifest).isFile();
    } catch {
      // Not here.
    }
    if (found) {
      return { root: dir, host: hostOfManifest(manifest) };
    }
  }
  return undefined;
}

/**
 * The project `file` belongs to: the nearest folder above it holding a `mod.toml` or a
 * `patina.toml` (see `projectAt`). Undefined when no folder above it holds either.
 */
function projectOf(file) {
  let dir = path.dirname(path.resolve(file));
  for (;;) {
    const project = projectAt(dir);
    if (project) {
      return project;
    }
    const up = path.dirname(dir);
    if (up === dir) {
      return undefined;
    }
    dir = up;
  }
}

/** Whether `patina --version` printed `text` as Manifold's `patina`: it names Manifold or an SDK. */
function isManifoldVersion(text) {
  return /\bmanifold\b|\bSDK\b/i.test(text || '');
}

/** `p` as a key that two spellings of one path share: case folded where paths ignore case. */
function pathKey(p) {
  const full = path.resolve(p);
  return process.platform === 'win32' || process.platform === 'darwin' ? full.toLowerCase() : full;
}

module.exports = { MANIFOLD, TOY, hostOf, hostOfManifest, projectAt, projectOf, isManifoldVersion, pathKey };
