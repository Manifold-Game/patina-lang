#!/usr/bin/env bash
# front-orch.sh <label-substring> [secs]: move each new lease request whose label contains the substring to
# the front of its queue, as it is requested (event-driven: tail -F on the lease log). For a bulk check that
# started before bulk-check-laptop.sh fronted its own steps.
pat=${1:?label substring}; secs=${2:-18000}
L=/home/logan/.local/state/bellows-lease/log.jsonl
timeout "$secs" bash -c '
  tail -n0 -F "$1" 2>/dev/null | grep --line-buffered "\"request\"" | grep --line-buffered -F "$2" |
  while IFS= read -r line; do
    id=$(printf "%s" "$line" | python3 -c "import sys,json; print(json.loads(sys.stdin.read()).get(\"id\",\"\"))")
    [ -n "$id" ] && lease admin reorder "$id" 0 >/dev/null 2>&1 && echo "fronted #$id $(date +%H:%M:%S)"
  done' _ "$L" "$pat"
