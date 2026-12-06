# An int overflow on the browser host

`int` arithmetic that overflows fails the run, the same on native and browser hosts
([decisions.md](../../../docs/decisions.md), "Types and values"). The native case is
`e2e/manifold/tests/probes_server.rs::each_int_operator_overflows_as_a_fault`; this
folder is the browser's.

- `patina-overflow`: a world component whose timer, every second, prints its run and
  adds past the largest int.
- `web/`: the engine's test game (canary-web's) with that mod baked, as
  `bench/browser-calls/web` bakes the call bench's.
- `build-web.sh`: builds the mod with this checkout's compiler and the page in the web
  tree `e2e/browser/build-bundle.sh` makes; `--restore` gives the tree its no-game page
  back.
- `overflow.mjs`: boots the page in headless Chromium and reads the server's console,
  `/scripts problems` and `/scripts log`, as a player reads them.

The test is `e2e/manifold/tests/proofs_r8_harness_browser_overflow.rs`, a release gate
(`e2e/manifold/release-gates.sh`): it needs the web tree, Node and Chromium. The
browser's wasm backend recovers the failed run's instance as a native host does, so
the overflow is a reported problem and the session carries on.
