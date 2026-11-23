#!/usr/bin/env bash
# The bulk merge's full check on the desktop: test mods first (Git Bash), then the affected tests
# from the base and workspace clippy (cmd.exe), in one slot.
W=/home/logan/Documents/manifold/.worktrees/merge-bulk
export LEASE_PRIO=10
LEASE_EST=40m PC_RUN_LABEL="orch: bulk $(git -C $W rev-parse --short HEAD) test mods" ~/.local/bin/desktop-run $W patina-bulk bash 'scripts/build-test-mod-cached.sh tools/test-mods/*/mod.toml' || echo "TEST-MODS FAILED"
LEASE_EST=150m PC_RUN_LABEL="orch: bulk $(git -C $W rev-parse --short HEAD) wide run + clippy" ~/.local/bin/desktop-run $W patina-bulk "python scripts/affected-tests.py --base 6d2df9a353 -- --no-fail-fast & cargo clippy --workspace --all-targets -- -D warnings"
