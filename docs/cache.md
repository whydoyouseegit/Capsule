# Repository and analysis cache

```sh
cap inspect owner/project
cap inspect owner/project --offline
cap inspect owner/project --fresh
cap cache info
cap cache size
cap cache list
cap cache prune
cap cache clean
```

Capsule resolves public branches through Git over HTTPS. On a hit it validates the cached tree and copies it into an independent temporary snapshot. On revision changes a temporary partial clone is seeded with known blob content and Git obtains missing objects. Git object history is discarded. Cached entries include the public URL, branch, revision, timestamps, engine version and a tree fingerprint. The selected subdirectory and CLI overrides participate in analysis keys. A fresh local snapshot includes uncommitted changes. Local source trees are never persisted as repository entries.

The cache lives below the application directory printed by `cap config path`. A file lock serializes updates. Staging and rename protect readers from incomplete entries. Checksums detect damaged trees and plans. Imported values and generated secrets are applied only after analysis. Cache storage excludes common credential paths. Environment templates are reduced to detection hints. Plans with runtime defaults are reanalyzed. Treat the cache as private, since arbitrary project source may itself contain sensitive text.

| Switch | Behavior |
| --- | --- |
| --fresh | Ignore previous source and analysis results and refresh them. Docker layers remain eligible |
| --no-cache | Refresh image inputs for application builds and disable Docker layer reuse |
| --offline | Avoid GitHub and registry requests. A public revision needs a healthy local snapshot. Launch needs all selected service and relay images and a matching previously built image on this daemon, or a supported local Compose image |

A Docker build can contact registries even with build-step networking disabled. Offline mode therefore refuses a missing image instead of attempting a rebuild. Offline conflicts with fresh, no-cache and browser launch. Runtime traffic is subject to Docker's internal network limitations.

Pruning removes damaged entries, entries older than 30 days and excess data over 1 GiB. Cleanup removes Capsule cache entries, leaving instances, Docker images and volumes intact. Files in other directories remain untouched.

## Measure a repository

Use a new private CAPSULE_HOME for the cold run. Repeat the same inspect command and compare duration_ms, source_cached and analysis_cached in JSON. Include network conditions and the Git SHA when reporting results. A warm online inspection still checks the remote revision.


## Git transport controls

Only public GitHub URLs and HTTPS transport are permitted for network sources. Git runs with noninteractive prompts, no submodule recursion, no global configuration and no credential helper. These environment variables affect Capsule's Git child processes without changing system settings.

| Variable | Default | Range | Meaning |
| --- | ---: | ---: | --- |
| CAPSULE_GIT_CONNECT_TIMEOUT | 12 | 1–120 | Seconds allowed for revision discovery with git ls-remote. Also sets Git's low-speed interval for a stalled HTTPS transfer below 128 bytes per second |
| CAPSULE_GIT_TIMEOUT | 90 | 1–1800 | Overall seconds for remote snapshot acquisition, including lock waits, transfers, retries and backoff |
| CAPSULE_GIT_RETRIES | 2 | 0–4 | Additional attempts after transient Git transport failures. Zero disables retries |

The connection limit bounds the initial Git handshake and revision lookup. It is not a DNS or TCP socket API. The overall limit cancels outstanding asynchronous Git operations. Synchronous local filesystem work can take additional time. Ctrl+C cancels the caller's pending transfer or retry delay. A retry uses a new private checkout and exponential backoff starting at 250 ms. Missing revisions, repository permissions and TLS verification failures require user attention.

A failed remote transfer leaves the prior snapshot available. Use `cap cache list` and explicitly request `cap inspect owner/project --offline` or pin a cached SHA with `--commit`. Capsule will not silently substitute an older revision after a failed network request. Inspecting an older cached commit by SHA does not promote it to the last observed branch head. The network controls do not affect local project snapshots.
