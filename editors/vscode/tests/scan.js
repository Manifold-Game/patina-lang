// Tokenize the repository's real Patina with the grammar and fail on what would show
// as obviously wrong colouring. The sources: every `.pta` under conformance/ and
// hosts/toy/, and every ```patina example in docs/book, docs/learn and
// docs/reference. For each line:
//
// - it ends where it started: nothing it opened (a string, an interpolation, braces
//   inside one) is still open, since Patina has no multi-line literal;
// - no part of it is scoped `invalid`, unless the example is one the compiler
//   refuses (a conformance mistake, a fence marked `fails=`);
// - a `//` outside a string is a comment, and a keyword outside a string or comment
//   is scoped as a keyword.
//
// Usage: node tests/scan.js

'use strict';

const fs = require('fs');
const path = require('path');
const vsctm = require('vscode-textmate');
const oniguruma = require('vscode-oniguruma');

const HERE = __dirname;
const REPO = path.resolve(HERE, '..', '..', '..');
const GRAMMAR = path.join(HERE, '..', 'syntaxes', 'patina.tmLanguage.json');
const KEYWORDS = [
  'break', 'continue', 'defer', 'else', 'emit', 'event', 'fail', 'fn', 'for', 'if', 'in',
  'let', 'match', 'needs', 'on', 'pub', 'return', 'try', 'var', 'wait', 'while',
];
const FENCE = /^(\s*)(`{3,}|~{3,})patina\b([^\n]*)\n([\s\S]*?)^\1\2\s*$/gm;

function files(dir, ext, out) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) {
      if (e.name !== 'target' && !e.name.startsWith('.')) {
        files(p, ext, out);
      }
    } else if (e.name.endsWith(ext)) {
      out.push(p);
    }
  }
  return out;
}

/** Every source to scan: its name, its first line, its text, and whether it compiles. */
function sources() {
  const out = [];
  for (const dir of ['conformance', 'hosts/toy']) {
    for (const file of files(path.join(REPO, dir), '.pta', [])) {
      const name = path.relative(REPO, file).replace(/\\/g, '/');
      const text = fs.readFileSync(file, 'utf8');
      out.push({ name, text, line: 1, strict: !/\/mistakes\//.test(name) });
    }
  }
  for (const dir of ['docs/book', 'docs/learn', 'docs/reference']) {
    for (const file of files(path.join(REPO, dir), '.md', [])) {
      const name = path.relative(REPO, file).replace(/\\/g, '/');
      const page = fs.readFileSync(file, 'utf8').replace(/\r\n/g, '\n');
      for (const m of page.matchAll(FENCE)) {
        const line = page.slice(0, m.index).split('\n').length + 1;
        const body = m[1] ? m[4].replace(new RegExp(`^${m[1]}`, 'gm'), '') : m[4];
        out.push({ name, text: body, line, strict: !/\bfails=/.test(m[3]) });
      }
    }
  }
  return out;
}

async function grammar() {
  const wasm = fs.readFileSync(require.resolve('vscode-oniguruma/release/onig.wasm'));
  await oniguruma.loadWASM(wasm.buffer.slice(wasm.byteOffset, wasm.byteOffset + wasm.byteLength));
  const registry = new vsctm.Registry({
    onigLib: Promise.resolve({
      createOnigScanner: (s) => new oniguruma.OnigScanner(s),
      createOnigString: (s) => new oniguruma.OnigString(s),
    }),
    loadGrammar: async (scope) =>
      scope === 'source.patina'
        ? vsctm.parseRawGrammar(fs.readFileSync(GRAMMAR, 'utf8'), GRAMMAR)
        : null,
  });
  return registry.loadGrammar('source.patina');
}

async function main() {
  const g = await grammar();
  // The state at the start of a line, as the grammar leaves it after an empty one.
  const root = g.tokenizeLine('', vsctm.INITIAL).ruleStack;
  const all = sources();
  const scripts = all.filter((s) => s.name.endsWith('.pta')).length;
  const examples = all.length - scripts;
  if (scripts < 30 || examples < 100) {
    throw new Error(`found only ${scripts} scripts and ${examples} examples`);
  }
  const problems = [];
  let lines = 0;
  for (const s of all) {
    s.text.split(/\r?\n/).forEach((line, i) => {
      lines += 1;
      const at = `${s.name}:${s.line + i}`;
      const r = g.tokenizeLine(line, vsctm.INITIAL);
      if (!r.ruleStack.equals(root)) {
        problems.push(`${at}: the line ends inside something it opened: ${line}`);
      }
      for (const t of r.tokens) {
        const word = line.slice(t.startIndex, t.endIndex);
        const scopes = t.scopes.join(' ');
        if (s.strict && scopes.includes('invalid')) {
          problems.push(`${at}: \`${word}\` is marked invalid (${scopes})`);
        }
        const inString = scopes.includes('string.quoted') && !scopes.includes('meta.embedded');
        const inComment = scopes.includes('comment');
        if (word.startsWith('//') && !inString && !inComment) {
          problems.push(`${at}: \`${word}\` is not a comment (${scopes})`);
        }
        if (KEYWORDS.includes(word) && !inString && !inComment && !/keyword|storage/.test(scopes)) {
          problems.push(`${at}: the keyword \`${word}\` is scoped ${scopes}`);
        }
      }
    });
  }
  for (const p of problems) {
    console.log(p);
  }
  console.log(
    `${scripts} scripts and ${examples} examples, ${lines} lines scanned: ${problems.length} problem(s)`
  );
  process.exitCode = problems.length ? 1 : 0;
}

main().catch((e) => {
  console.error(e);
  process.exitCode = 2;
});
