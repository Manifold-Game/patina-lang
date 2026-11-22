# Hosting Patina's releases

Releases are served at `https://docs.manifold.quest/patina/<version>/` (the owner's call, Q2),
from the same host and Caddy site as the modding docs. Nothing has been published yet.

| Step | Script | Network |
|---|---|---|
| Build each platform's archive | `../build.sh` (Linux), `../build.ps1` (Windows) | none |
| Lay out `patina/<version>/` and sign `SHA256SUMS` | `../stage-site.sh --version <v> <archive>...` | none |
| Check a staged release | `../verify.sh <site>/patina/<v>` | none |
| Upload it | `../publish.sh --version <v>` (dry run); `--apply` with `PATINA_PUBLISH_APPROVED=<v>` | `ssh`/`rsync` to the docs host |

On the host, `/srv/patina-releases/<version>/` holds one release and is never replaced, and
`/srv/patina-releases/latest.txt` names the newest. `manifold-docs.patina.caddy` is the route
the docs site's Caddy file needs before the first upload.
