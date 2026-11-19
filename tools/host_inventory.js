// Lists every name the example corpus uses but doesn't define: the types, members,
// functions and events a host (and its base library) must provide.
//
//   node tools/host_inventory.js                      writes examples/host-names.json
//   node tools/host_inventory.js --host <host.json>   also checks each name against a
//                                                     host description and lists the
//                                                     ones it doesn't describe
//
// Manifold's host description is `crates/manifold-wasm-abi/wit/host.json` in the engine
// repository (`cargo mod host-description` prints the one an engine build was made with).
// The check matches Patina's spelling to the host's loosely: a member by its kind and
// name, a free function by name on any kind, an event by name (`entity.motion.ended` as
// `motion_ended` too). Names the host doesn't describe are either base library code or
// gaps; the list is for reading, not a pass or fail.
//
// It is a token-level scan, not the checker: it knows a variable's type only when the
// source annotates it (`player: Player`, `needs brain: Brain`), so chains starting
// from unannotated locals are skipped and counted.
const fs = require('fs');
const path = require('path');
const ROOT = path.join(__dirname, '..');
const EX = path.join(ROOT, 'examples');

const KEYWORDS = new Set(('component block item brush gizmo trait struct enum amount data type extend fn import pub unique client ' +
  'deprecated let var sync needs event upgrade on predicted every request if else match for in while break continue return ' +
  'fail fails try wait until first start defer server emit with where as was none true false self me mod at_most chance ' +
  'div step down_to and or not').split(' '));
const PRIMS = new Set('int float bool string text time angle distance speed'.split(' '));
// Roots that are always the host's, whatever the file declares.
const ROOT_TYPES = { world: 'World', entity: 'Entity', block: 'Block', item: 'ItemStack', holder: 'Player', realm: 'Realm',
  experience: 'Experience', edit: 'Stroke', draw: 'Draw', handle: 'Handles', me: 'Player', data: 'Data' };

function files(dir, out = []) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) files(p, out); else if (p.endsWith('.pta')) out.push(p);
  }
  return out;
}

function tokens(src) {
  const re = /\/\/[^\n]*|"(?:\\.|[^"\\])*"|@[a-z0-9_-]+:[a-z0-9_/.-]+|\d[\d_]*(?:\.\d+)?[a-z]*(?:\/[a-z]+)?|[A-Za-z_][A-Za-z0-9_]*|\?\.|=>|->|\.\.|[^\s]/g;
  const out = [];
  let m;
  while ((m = re.exec(src))) if (!m[0].startsWith('//')) out.push(m[0]);
  return out;
}

// Mistakes, and comparisons (an option a decision rejected), ask nothing of a host.
const scripts = files(path.join(EX, 'scripts')).filter(f => !f.includes(`${path.sep}mistakes${path.sep}`) && !f.includes(`${path.sep}compare${path.sep}`));
const fragments = files(path.join(EX, 'decisions')).filter(f => f.includes('.decided.'));

// Pass 1: everything the corpus itself defines.
const defined = new Set();
const defineFrom = toks => {
  for (let i = 0; i < toks.length - 1; i++) {
    const [a, b, c] = [toks[i], toks[i + 1], toks[i + 2]];
    if (['component', 'block', 'item', 'brush', 'struct', 'enum', 'trait', 'amount', 'type', 'fn', 'event', 'let', 'var', 'needs', 'data'].includes(a) && /^[A-Za-z_]/.test(b) && !KEYWORDS.has(b)) defined.add(b);
    if (a === 'for' && /^[a-z_]/.test(b)) defined.add(b);
    if (a === 'request' && /^[a-z_]/.test(b)) defined.add(b);
    if (/^[a-z_][A-Za-z0-9_]*$/.test(a) && b === ':' && c && (/^[A-Z]/.test(c) || PRIMS.has(c) || c === '[' || c === '..' || /^\d/.test(c))) defined.add(a);
  }
  // enum cases and struct fields: words at the start of lines inside enum/struct bodies are caught by `name:` or listed bare
  for (let i = 0; i < toks.length; i++) {
    if (toks[i] === 'enum') {
      let j = toks.indexOf('{', i);
      let depth = 0;
      for (; j < toks.length; j++) {
        if (toks[j] === '{') depth++; else if (toks[j] === '}') { if (--depth === 0) break; }
        else if (depth === 1 && /^[a-z_]/.test(toks[j]) && (toks[j - 1] === '{' || toks[j - 1] === ',' || toks[j - 1] === ')' || /^[a-z_]/.test(toks[j - 1]))) defined.add(toks[j]);
      }
    }
  }
};
const sources = {};
for (const f of [...scripts, ...fragments]) {
  const src = fs.readFileSync(f, 'utf8');
  sources[f] = tokens(src);
  defineFrom(sources[f]);
}

// Pass 2: what the corpus uses but doesn't define.
const names = {}; // key -> {kind, uses, files:Set, script:bool}
const note = (key, kind, file) => {
  const rel = path.relative(ROOT, file).replace(/\\/g, '/');
  const n = (names[key] = names[key] || { kind, uses: 0, files: new Set(), in_scripts: false });
  n.uses++;
  n.files.add(rel);
  if (rel.startsWith('examples/scripts/')) n.in_scripts = true;
};
let unresolved = 0;
for (const [f, toks] of Object.entries(sources)) {
  const types = Object.assign({}, ROOT_TYPES);
  for (let i = 0; i < toks.length - 2; i++) if (/^[a-z_]/.test(toks[i]) && toks[i + 1] === ':' && /^[A-Z]/.test(toks[i + 2])) types[toks[i]] = toks[i + 2];
  for (let i = 0; i < toks.length; i++) {
    const t = toks[i], prev = toks[i - 1], next = toks[i + 1];
    if (/^[A-Z][A-Za-z0-9]*$/.test(t) && !defined.has(t) && prev !== '.' && prev !== '?.') note(t, 'type', f);
    // event handlers: on name / on a.b
    if (t === 'on' && next && !['every', 'request'].includes(next)) {
      let j = i + 1, chain = [toks[j]];
      while (toks[j + 1] === '.') { chain.push(toks[j + 2]); j += 2; }
      const last = chain[chain.length - 1];
      if (!defined.has(last) && /^[a-z_]/.test(chain[0])) note(chain.length === 1 ? `event ${last}` : `event ${(types[chain[0]] || chain[0])}.${chain.slice(1).join('.')}`, 'event', f);
      i = j;
      continue;
    }
    // free functions: name( not after a dot, not defined
    if (/^[a-z_][a-z0-9_]*$/.test(t) && next === '(' && prev !== '.' && prev !== '?.' && prev !== 'fn' && !defined.has(t) && !KEYWORDS.has(t)) note(`${t}()`, 'function', f);
    // static members of host types: ItemStack.mint(…), Coins.zero
    if (/^[A-Z][A-Za-z0-9]*$/.test(t) && !defined.has(t) && next === '.' && /^[a-z_]/.test(toks[i + 2] || '') && prev !== '.') {
      note(`${t}.${toks[i + 2]}${toks[i + 3] === '(' ? '()' : ''}`, 'member', f);
    }
    // member chains from a typed root
    if (/^[a-z_][a-z0-9_]*$/.test(t) && (next === '.' || next === '?.') && prev !== '.' && prev !== '?.' && !KEYWORDS.has(t)) {
      let type = types[t] || (defined.has(t) ? null : null);
      if (!type) { unresolved++; continue; }
      let j = i;
      while ((toks[j + 1] === '.' || toks[j + 1] === '?.') && toks[j + 2]) {
        const member = toks[j + 2];
        if (/^[A-Z]/.test(member)) { type = member; j += 2; if (toks[j + 1] === '?') j++; continue; } // component access
        if (defined.has(member)) break;
        const called = toks[j + 3] === '(';
        note(`${type}.${member}${called ? '()' : ''}`, 'member', f);
        break; // the result's type is unknown without the checker
      }
    }
  }
}

const list = Object.entries(names)
  .filter(([k]) => !/^(Some|None)$/.test(k))
  .map(([name, v]) => ({ name, kind: v.kind, uses: v.uses, in_scripts: v.in_scripts, files: [...v.files].sort() }))
  .sort((a, b) => a.kind.localeCompare(b.kind) || a.name.localeCompare(b.name));
fs.writeFileSync(path.join(EX, 'host-names.json'), JSON.stringify({ unresolved_chains: unresolved, names: list }, null, 2) + '\n');
const hostArg = process.argv.indexOf('--host');
if (hostArg > 0) {
  const host = JSON.parse(fs.readFileSync(process.argv[hostArg + 1], 'utf8'));
  const kinds = host.kinds || {};
  const typeNames = new Set([...Object.keys(kinds), ...Object.keys(host.types || {}), ...Object.keys(host.field_kinds || {})]);
  const membersOf = k => new Set([...Object.keys((kinds[k] || {}).members || {}), ...Object.keys((kinds[k] || {}).events || {})]);
  const anyMember = new Set(Object.keys(kinds).flatMap(k => [...membersOf(k)]));
  const anyEvent = new Set(Object.keys(kinds).flatMap(k => Object.keys(kinds[k].events || {})));
  const described = n => {
    const bare = n.name.replace(/\(\)$/, '');
    if (n.kind === 'type') return typeNames.has(bare);
    if (n.kind === 'function') return anyMember.has(bare);
    if (n.kind === 'member') { const [t, m] = bare.split('.'); return kinds[t] ? membersOf(t).has(m) : false; }
    const chain = bare.replace(/^event /, '').split('.');
    const last = chain[chain.length - 1], joined = chain.slice(1).join('_');
    return anyEvent.has(last) || anyEvent.has(joined);
  };
  const missing = list.filter(n => !described(n));
  console.log(`host ${host.contract_version || '?'} (${host.contract_hash || 'no hash'}): ${list.length - missing.length} of ${list.length} names described; not described:`);
  for (const n of missing) console.log(`  ${n.kind.padEnd(8)} ${n.name}${n.in_scripts ? '' : '  (fragments only)'}`);
}
console.log(`${list.length} names (${list.filter(n => n.kind === 'type').length} types, ${list.filter(n => n.kind === 'member').length} members, ${list.filter(n => n.kind === 'function').length} functions, ${list.filter(n => n.kind === 'event').length} events); ${unresolved} chains from unannotated roots skipped`);
