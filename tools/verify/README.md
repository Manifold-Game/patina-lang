# Verification scripts

The scripts the November 2026 run used to verify the compiler, copied here on 2026-11-23 as
they stood on the laptop. Until then they lived only in the laptop's home folder. They are
kept as they ran: paths name the laptop's checkouts (`~/Documents/patina-lang`,
`~/Documents/manifold`) and the desktop's build folder (`C:\Users\OWNER\cc-patina`), so
they need editing before they run anywhere else.

## `laptop-bin/` (from `~/.local/bin`)

| Script | What it does |
|---|---|
| `patina-verify <ref> [quick\|full]` | Checks out `<ref>` in `~/Documents/patina-lang` and runs fmt, check, the suite, the ladder, the build and clippy; `full` adds the engine end-to-end suite, the browser bundle and `e2e/manifold/release-gates.sh`. |
| `patina-e2e <checkout> <cmd>` | Runs an end-to-end build with the engine and Enki bound at one fixed path, so every checkout hits the same engine build. |
| `patina-desktop-run <worktree> <slot> "<cmd>"` | Pushes a worktree's committed head to the Windows desktop over ssh and runs an untimed build or test there. |
| `power-check` | Refuses a run on a throttled machine. |

## `run-bin/` (from `~/patina-logs/bin`)

The engine-side checks (`bulk-check*.sh`, `bulk-full-run.sh`), the gate reruns
(`gate-*.sh`, `gates-*.sh`, `e2e-and-gate.sh`), the quick browser and smoke checks, and the
orchestrator's waiting helpers (`orch-*`, `any-wait`, `front-orch.sh`).

## What they need

- `lease` and `leased`, which give one job at a time a machine (`lease run laptop -- …`).
- `bellows`, the build cache (`bellows run -- cargo …`).
- An engine checkout linked at `engine/` (`tools/link-engine.ps1` on Windows), a base
  checkout at `base/` and an Enki checkout at `enki/`. None of the three is pinned by this
  repository.
- `cargo-mod` built from the linked engine (`run-bin/cargo-mod.rev` is the engine commit
  the run's copy was built from).
