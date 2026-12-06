// node compile.mjs <patina_web.wasm> --request <request.json> --response <response.json>
// node compile.mjs <patina_web.wasm> --engine <checkout or SDK> --mod <folder> [--with <folder>]... [--out <component.wasm>]
//
// Runs the compiler's wasm build (crates/patina-web) as a host would: the request (a
// mod folder and a host bundle, as files) goes into the module's memory, `patina_compile`
// builds it, and the response comes back as JSON. With --engine and --mod the request
// is made from those folders: the host bundle's files under `sdk/`, the mod's under
// `mod/`, each --with folder under `with<n>/`. Exits 0 when the mod built.
import { readFile, writeFile, readdir, stat } from 'node:fs/promises';
import { argv, exit, stdout, stderr } from 'node:process';
import path from 'node:path';

const [, , wasmPath, ...rest] = argv;
const opts = { with: [] };
for (let i = 0; i < rest.length; i += 2) {
  const key = rest[i].replace(/^--/, '');
  if (key === 'with') opts.with.push(rest[i + 1]);
  else opts[key] = rest[i + 1];
}
if (!wasmPath || !(opts.request || (opts.engine && opts.mod))) {
  stderr.write('usage: node compile.mjs <patina_web.wasm> (--request <json> [--response <json>] | --engine <dir> --mod <dir> [--with <dir>]... [--out <component.wasm>])\n');
  exit(2);
}

// Every text file under `dir`, by its path from `dir`, '/'-separated; `target/` and
// dot-folders skipped, as the compiler never reads them.
async function walk(dir, into, as) {
  for (const name of (await readdir(dir)).sort()) {
    const full = path.join(dir, name);
    const s = await stat(full);
    if (s.isDirectory()) {
      if (name === 'target' || name.startsWith('.')) continue;
      await walk(full, into, `${as}/${name}`);
    } else if (!/\.(wasm|mod|png|ogg|bin)$/.test(name)) {
      into[`${as}/${name}`] = (await readFile(full, 'utf8')).replace(/\r\n/g, '\n');
    }
  }
}

// The host bundle's files, laid out as a checkout holds them.
async function sdkFiles(engine, into) {
  const wit = 'crates/manifold-wit/wit';
  const read = async (rel) => {
    into[`sdk/${rel}`] = await readFile(path.join(engine, rel), 'utf8');
  };
  for (const name of ['ORDER', 'host.json', 'contract.json']) await read(`${wit}/${name}`);
  await read('crates/manifold-contract/signatures.txt');
  const order = into[`sdk/${wit}/ORDER`].split('\n').map((l) => l.trim()).filter((l) => l && !l.startsWith('#'));
  for (const dir of order) {
    for (const name of (await readdir(path.join(engine, wit, dir))).sort()) {
      if (name.endsWith('.wit')) await read(`${wit}/${dir}/${name}`);
    }
  }
  for (const name of (await readdir(path.join(engine, 'docs/engine-content'))).sort()) {
    if (name.endsWith('.ron')) await read(`docs/engine-content/${name}`);
  }
}

let request;
if (opts.request) {
  request = await readFile(opts.request, 'utf8');
} else {
  const files = {};
  await sdkFiles(opts.engine, files);
  await walk(opts.mod, files, 'mod');
  const withDirs = [];
  for (const [i, w] of opts.with.entries()) {
    await walk(w, files, `with${i}`);
    withDirs.push(`with${i}`);
  }
  request = JSON.stringify({ sdk: 'sdk', mod: 'mod', with: withDirs, files });
}

const { instance } = await WebAssembly.instantiate(await readFile(wasmPath), {});
const { memory, patina_alloc, patina_free, patina_compile } = instance.exports;
const bytes = new TextEncoder().encode(request);
const at = patina_alloc(bytes.length);
new Uint8Array(memory.buffer, at, bytes.length).set(bytes);
const out = patina_compile(at, bytes.length);
patina_free(at, bytes.length);
const len = new DataView(memory.buffer).getUint32(out, true);
const text = new TextDecoder().decode(new Uint8Array(memory.buffer, out + 4, len).slice());
patina_free(out, 4 + len);

const response = JSON.parse(text);
if (opts.response) await writeFile(opts.response, text);
for (const d of response.diagnostics) stdout.write(`${d}\n`);
for (const n of response.notes) stdout.write(`${n}\n`);
stdout.write(`${response.summary}\n`);
if (opts.out && response.component) await writeFile(opts.out, Buffer.from(response.component, 'base64'));
exit(response.built ? 0 : 1);
