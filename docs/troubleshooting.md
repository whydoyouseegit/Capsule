# Troubleshooting

Start with `cap doctor`, `cap ls` and `cap explain E_DOCKER`. For automation, add --json and inspect the failing stage. Use --verbose for timings and evidence. Keep credentials and complete inspect output out of reports.

| Symptom | Checks |
| --- | --- |
| CLI missing or wrong version | Run `Get-Command cap -All`, `where cap` or `type -a cap`. Check the Cargo bin directory |
| Engine unavailable | Run `docker version`, `docker context ls` and `docker context inspect`. Capsule accepts local sockets and Windows named pipes |
| Windows Linux engine missing | Follow the [Windows operator guide](docker-windows.md). Check Docker Desktop status, `wsl --status`, `wsl --list --verbose` and Task Manager's CPU page. An unknown virtualization status is inconclusive |
| Permission denied | Check the selected socket or pipe and the current account. Avoid granting Docker access to untrusted users |
| No matching offline image | Build once online with identical sources and settings. Keep the image, the relay and selected service images |
| Unknown database | Check --verbose evidence. Choose --db postgres or another actual provider. Remove conflicting imports |
| Service failing | Use `cap services NAME` and `cap service logs NAME SERVICE`. Check disk space, image platform and memory |
| App unhealthy | Bind to all interfaces inside the container. Check start.port and healthcheck.path. Inspect `cap logs NAME` |
| Migration failed | Check the tool and managed target. Inspect `cap migrate status NAME` for a registered instance and check retained volumes |
| Keyring locked | Unlock the credential store, or choose --temporary-env before launch |
| Interrupted operation | Use `cap ls` to reconcile known containers and `cap doctor` to identify untracked containers. A forced kill can leave a partial instance marked FAILED. Inspect ownership labels, then use `cap remove NAME` to discard the failed deployment and retain its named volumes |

Doctor does not start WSL, change the selected Docker context, edit profiles, modify firmware or install dependencies. A check can be unavailable because of permissions or platform limitations.
