#!/usr/bin/env bash
# Deploy the Patina site (patinalang.org) to the VPS that serves it.
#
#   site/deploy.sh            dry run: builds locally, prints the plan, connects to nothing
#   site/deploy.sh --apply    deploys
#
# Run from a clean checkout of the revision to publish. Needs:
#   SITE_BIND_ADDR  the VPS address Caddy binds (the patinalang.org A record); required
#                   for --apply, so the address is not kept in the repository
#   MDBOOK          the mdbook binary (or mdbook on PATH)
#   SITE_HOST       the SSH host (default hetzner); SITE_KEEP_RELEASES (default 5)
#
# --apply builds and link-checks the site (site/build.py), uploads it with rsync to
# /srv/patina-site/releases/<revision> (hard-linking files unchanged since the live
# release), installs site/patina-site.caddy only if it changed (then `caddy validate`,
# restoring the previous file if Caddy rejects it, and `systemctl reload caddy`, never a
# restart), points /srv/patina-site/current at the new release atomically, and deletes
# releases beyond the newest five, never the live one.
set -euo pipefail

HOST="${SITE_HOST:-hetzner}"
BIND="${SITE_BIND_ADDR:-}"
KEEP="${SITE_KEEP_RELEASES:-5}"
SITE=/srv/patina-site
CADDY_SITE=/etc/caddy/Caddyfile.d/patina-site.caddy
cd "$(dirname "$0")/.."

apply=0
case "${1:-}" in
  --apply) apply=1 ;;
  ""|--dry-run) ;;
  *) echo "usage: site/deploy.sh [--dry-run | --apply]" >&2; exit 2 ;;
esac

rev="$(git rev-parse --short=12 HEAD)"
if [ -n "$(git status --porcelain -- docs site)" ]; then
  if [ $apply = 1 ]; then
    echo "Commit the site sources first: a release is named by its git revision ($rev)." >&2
    exit 1
  fi
  echo "note: uncommitted site changes; an --apply run refuses until they are committed"
fi
if [ -z "$BIND" ]; then
  if [ $apply = 1 ]; then
    echo "Set SITE_BIND_ADDR to the VPS address Caddy binds (the patinalang.org A record)." >&2
    exit 1
  fi
  BIND='<SITE_BIND_ADDR>'
elif ! [[ $BIND =~ ^[0-9A-Fa-f:.]+$ ]]; then
  echo "SITE_BIND_ADDR must be an IPv4 or IPv6 address, not '$BIND'." >&2
  exit 1
fi

python3 site/build.py
book=target/site/book
release="$SITE/releases/$rev"
caddy_file=target/site/patina-site.caddy
sed "s|@SITE_BIND_ADDR@|$BIND|" site/patina-site.caddy >"$caddy_file"

REMOTE_SCRIPT=$(cat <<REMOTE
set -euo pipefail
cd $SITE
caddy_changed=0
if ! sudo cmp -s $SITE/caddy/patina-site.caddy $CADDY_SITE; then
  backup=""
  if sudo test -f $CADDY_SITE; then backup=\$(mktemp); sudo cp $CADDY_SITE "\$backup"; fi
  sudo install -m 644 $SITE/caddy/patina-site.caddy $CADDY_SITE
  if ! sudo caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile >/dev/null 2>&1; then
    if [ -n "\$backup" ]; then sudo install -m 644 "\$backup" $CADDY_SITE; else sudo rm -f $CADDY_SITE; fi
    echo "Caddy rejected patina-site.caddy; restored the previous site file, other sites untouched" >&2
    exit 1
  fi
  if [ -n "\$backup" ]; then rm -f "\$backup"; fi
  caddy_changed=1
fi
ln -sfn releases/$rev current.next
mv -Tf current.next current
if [ \$caddy_changed = 1 ]; then sudo systemctl reload caddy; fi
live=\$(basename "\$(readlink -f current)")
ls -1t releases | { grep -vxF "\$live" || true; } | tail -n +$KEEP | while read -r old; do
  rm -rf -- "releases/\$old"
done
if curl -fsS -o /dev/null --resolve "patinalang.org:443:$BIND" https://patinalang.org/; then
  echo "patinalang.org serves release $rev"
else
  echo "warning: https://patinalang.org/ did not answer yet (DNS or the first certificate?)" >&2
fi
REMOTE
)

prepare=(ssh "$HOST" "if [ ! -d $SITE ]; then sudo install -d -m 755 -o \$(id -un) -g \$(id -gn) $SITE; fi; mkdir -p $release $SITE/caddy")
upload=(rsync -az --delete "--chmod=D755,F644" "$book/" "$HOST:$release/")
upload_caddy=(rsync -a --chmod=F644 "$caddy_file" "$HOST:$SITE/caddy/patina-site.caddy")

if [ $apply = 0 ]; then
  echo
  echo "Dry run: nothing was sent to $HOST. Plan for release $rev:"
  echo "  ${prepare[*]}"
  echo "  ${upload[*]}   (--link-dest=$SITE/current/ once it exists)"
  echo "  ${upload_caddy[*]}"
  echo "  ssh $HOST bash -s <<'REMOTE'"
  while IFS= read -r line; do printf '    %s\n' "$line"; done <<<"$REMOTE_SCRIPT"
  echo "  REMOTE"
  echo
  echo "Changes on $HOST: $release/ ($(find "$book" -type f | wc -l) files), $SITE/current -> releases/$rev,"
  echo "$CADDY_SITE (only if it differs; then caddy validate and reload), releases beyond the newest $KEEP."
  echo "Run with --apply to deploy."
  exit 0
fi

"${prepare[@]}"
if ssh "$HOST" test -e "$SITE/current"; then
  upload=("${upload[@]:0:4}" "--link-dest=$SITE/current/" "${upload[@]:4}")
fi
"${upload[@]}"
"${upload_caddy[@]}"
ssh "$HOST" bash -s <<<"$REMOTE_SCRIPT"
