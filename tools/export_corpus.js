// Exports the design sketchbook (design/sketchbook.html) into examples/ as a test
// corpus: every script view, every "Make mistakes" variant with its expected error,
// and every decision option's code as a fragment.
//
//   node tools/export_corpus.js            (from anywhere; writes examples/)
const fs = require('fs');
const path = require('path');
const ROOT = path.join(__dirname, '..');
const html = fs.readFileSync(path.join(ROOT, 'design', 'sketchbook.html'), 'utf8');
const js = html.split('<script>')[1].split('</script>')[0];
const pre = js.slice(0, js.indexOf('const state='));
const SCRIPTS = eval(pre + '\n;SCRIPTS');

const OUT = process.argv[2] || path.join(ROOT, 'examples');
for (const f of ['scripts', 'decisions', 'INDEX.md', 'corpus.json']) fs.rmSync(path.join(OUT, f), { recursive: true, force: true });  // README.md stays
const write = (p, s) => { fs.mkdirSync(path.dirname(p), { recursive: true }); fs.writeFileSync(p, s.endsWith('\n') ? s : s + '\n'); };
const slug = s => s.toLowerCase().replace(/`/g, '').replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').slice(0, 48) || 'snippet';
// A view's kind by its label: a script, data, a manifest, or a folder's hand-listed
// asset keys (`assets.txt`, which the ladder reads as a mod's own).
const extOf = label => (label.match(/\.(pta|ron|toml|txt)\b/) || [, 'pta'])[1];
const fileOf = (view) => {
  const m = view.label.match(/([A-Za-z0-9_.\/-]+\.(?:pta|ron|toml|txt))/);
  if (m) return m[1].replace(/\//g, '__');
  return `${view.key}.pta`;
};
const looksLike = code => {
  const t = code.trimStart();
  if (/^(#|\[[a-z_]+\]|[a-z_]+ = )/m.test(t) && /^\[(mod|dependencies)\]/m.test(code)) return 'toml';
  if (/^\s*(\/\/[^\n]*\n\s*)*(\(|\[|[A-Z][A-Za-z]*\()/.test(t) && !/\b(component|fn|let|var|on|block|item|brush|gizmo|trait|struct|enum|pub)\b/.test(t.split('\n').filter(l => !l.trim().startsWith('//')).slice(0, 3).join(' '))) return 'ron';
  return 'pta';
};

const corpus = [];
let nScripts = 0, nViews = 0, nMistakes = 0, nFrags = 0;
const index = ['# Corpus index', '', 'Generated from the design sketchbook by `tools/export_corpus.js` from `design/sketchbook.html`. Do not edit by hand: change the sketchbook and export again.', ''];

for (const s of SCRIPTS.slice().sort((a, b) => a.n - b.n)) {
  const dir = `scripts/${String(s.n).padStart(2, '0')}-${s.id}`;
  index.push(`## ${s.n}. ${s.title} (\`${dir}\`)`, '');
  if (s.persona) index.push(s.persona, '');
  if (s.views) {
    nScripts++;
    for (const v of s.views) {
      if (v.hash) { index.push(`- (${v.label}: a rejected syntax shown for comparison, not exported)`); continue; }
      // A view marked "(comparison)" shows an option a decision rejected, written out
      // whole to compare (03's nowait): it goes in `compare/`, parsed and not checked.
      const comparison = v.label.includes('(comparison)');
      const f = `${dir}/${comparison ? 'compare/' : ''}${fileOf(v)}`;
      write(path.join(OUT, f), v.code);
      corpus.push({ path: f, kind: comparison ? 'comparison' : 'script', script: s.id, lang: extOf(f) });
      nViews++;
      index.push(`- \`${f}\` (${v.label}${comparison ? ': an option a decision rejected, shown to compare; it parses and is not checked' : ''})`);
      for (const m of v.mistakes || []) {
        const lines = v.code.split('\n');
        const i = lines.findIndex(l => l.includes(m.anchor));
        if (i < 0 || !lines[i].includes(m.good)) { console.error(`skip mistake ${s.id}/${m.id}: anchor or good text not found`); continue; }
        lines[i] = lines[i].replace(m.good, m.bad);
        const ext = extOf(f);
        const mf = `${dir}/mistakes/${m.id}.${ext}`;
        write(path.join(OUT, mf), lines.join('\n'));
        const expect = { line: i + 1, token: m.token, message: m.msg, help: m.help || '', fix: m.fix || '' };
        write(path.join(OUT, `${dir}/mistakes/${m.id}.expect.json`), JSON.stringify(expect, null, 2));
        corpus.push({ path: mf, kind: 'mistake', script: s.id, of: f, lang: ext, expect });
        nMistakes++;
        index.push(`  - mistake \`${m.id}\`: line ${i + 1}, \`${m.token}\`: ${m.msg}`);
      }
    }
    index.push('');
  } else {
    index.push('_No script yet._', '');
  }
  for (const d of s.decisions || []) {
    (d.opts || []).forEach((o, k) => {
      if (!o.code) return;
      const status = o.status || 'option';
      const lang = looksLike(o.code);
      const ff = `decisions/${d.id}/${String(k + 1).padStart(2, '0')}-${slug(o.label)}.${status}.${lang}`;
      write(path.join(OUT, ff), o.code);
      corpus.push({ path: ff, kind: 'fragment', script: s.id, decision: d.id, title: d.title, option: o.label, status, lang });
      nFrags++;
    });
  }
}

write(path.join(OUT, 'corpus.json'), JSON.stringify({ generated_from: 'design sketchbook', scripts: nScripts, files: nViews, mistakes: nMistakes, fragments: nFrags, entries: corpus }, null, 2));
write(path.join(OUT, 'INDEX.md'), index.join('\n'));
console.log(JSON.stringify({ scripts: nScripts, files: nViews, mistakes: nMistakes, fragments: nFrags }));
