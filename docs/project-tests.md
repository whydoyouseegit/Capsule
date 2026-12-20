# Project tests

Inspect the detected commands before approving a run.

```sh
cap test myapp --list
cap test myapp
cap test myapp --watch
cap test myapp --list --json
cap test myapp --yes --json
```

The instance must exist. Discovery only reads a private source snapshot and instance metadata. Local discovery uses the current project files. GitHub discovery uses the instance commit. A successfully recovered deployment uses its active private workspace. Offline mode requires the snapshot and all required images in the local stores.

The command preview shows each runner, package test script when present, memory, CPU, PID limits and temporary services. Script text and logs pass through the secret filter. Treat the output as potentially sensitive. Interactive runs require approval. In automation, review the plan with `--list` before using `--yes`. Changes to the approved plan, source fingerprint or application image invalidate the selection before execution.

Watch mode checks local source snapshots every second while idle. It runs tests again on changes and requests approval for command or resource changes. The test code itself can change between runs. Only watch a trusted working directory. Ctrl+C stops the watcher or interrupts a running test. Watch mode cannot run with `--list` or `--json`.

## Discovery

| Evidence | Selected runner |
| --- | --- |
| Nonempty package test script | `npm test`, `pnpm test` or `yarn test` from the package manager declaration or lockfile |
| Vitest or Jest dependency and matching tests or configuration, without a test script | The local Vitest or Jest executable in `node_modules/.bin` |
| Python test files and pytest configuration, requirement or import | `python -m pytest` |
| Python test files importing unittest without pytest evidence | `python -m unittest discover` |
| Cargo package or workspace manifest | `cargo test --offline` |
| Go module with test files | `go test ./...` |

Discovery skips the default npm “no test specified” script. An empty plan prints **No tests detected**. A successful runner exit only confirms what the selected command checked. Test counts and coverage are framework-specific.

## Isolation and dependencies

Each runner gets a new unprivileged container based on the deployment's immutable image ID. Capsule copies a filtered snapshot using the Docker CLI, keeps the original directory unmounted and exposes installed Node dependencies through the image working directory. The container has no host ports, Docker socket, host mounts or application volumes. CPU, memory and PID limits follow the application profile. Each runner has a ten-minute deadline including service preparation.

Tests receive a fresh environment. Capsule clears application-specific image variables, preserves tool paths and locale settings, and supplies test-mode flags and any freshly generated local credentials. It never imports stored application credentials or an application env file. Existing image layers and committed source can contain hard-coded secrets. Inspect both before testing unfamiliar projects.

Without services, networking is disabled. Managed or confidently detected databases and caches use a separate internal bridge per runner. New service containers have unique credentials and temporary storage. Capsule removes them after completion. A missing official service image can require a Docker pull before testing. Use `--offline` to forbid pulls. No application database is reused. Migration commands are never inferred for tests. The test suite must initialize the schema it needs.

Capsule does not install missing runners. The application image must provide a POSIX shell, basic file utilities, the chosen toolchain and required dependencies. Rebuild the deployment after dependency changes. A minimal runtime image without test tools cannot run the corresponding suite. A Rust or Go runner requires an appropriate project-supplied image. Recognizing a test command does not add automatic application launch support for that language.

## Results and repairs

The JSON result contains the approved tests, runner exit codes, elapsed milliseconds and a bounded tail of sanitized output. Failed commands return a nonzero CLI exit status. Test output is omitted from patch history.

A [patch verification](patches.md) uses a clean build, the detected suite and an HTTP readiness check. Test failures prevent the patch from reaching Verified. A successful build without a readiness check remains Build passed. Verification without a detected suite reports test status as unavailable.

## Local Docker integration test

On a disposable Linux Docker host with official image and npm registry access, run the opt-in suite.

```sh
cargo test --locked -p capsule-cli --test project_tests -- --ignored --test-threads=1
```

The fixture writes an application-only PostgreSQL marker. Two independent test runs check that the marker is absent, create a table with the same name on both runs, and check that application credentials, the Docker socket and the local env file are absent. The ordinary workspace test command skips this live case.
