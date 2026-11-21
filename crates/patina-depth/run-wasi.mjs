// node run-wasi.mjs <depth-probe.wasm> [shape…]: run the probe built for wasm32-wasip1,
// the engine checkout (ENGINE, else ../../engine) mapped at /engine so the link is
// measured too.
import { readFile } from 'node:fs/promises';
import { WASI } from 'node:wasi';
import { argv, env, exit } from 'node:process';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const [, , wasmPath, ...args] = argv;
const here = path.dirname(fileURLToPath(import.meta.url));
const engine = env.ENGINE ?? path.join(here, '../../engine');
const wasi = new WASI({
  version: 'preview1',
  args: ['depth-probe', ...args],
  env: { PATINA_MANIFOLD_ENGINE: '/engine' },
  preopens: { '/engine': engine },
  returnOnExit: true,
});
const module = await WebAssembly.compile(await readFile(wasmPath));
const instance = await WebAssembly.instantiate(module, wasi.getImportObject());
exit(wasi.start(instance));
