# Operations reference

## Launch and recovery

A launch validates inputs and requirements, resolves the source, snapshots, scans, detects the stack, analyzes variables, checks policy, prepares the plan and requests confirmation. After approval it prepares isolation, starts and checks selected services, builds or selects an image, optionally migrates the database, creates and starts the application and relay, checks the application, registers the result and resolves the local URL.

The JSON stages contain measured durations and states. The SQLite record includes source, revision when available, selected application path, runtime, framework, configuration reference, Unix timestamps in seconds, port mapping, limits, ownership IDs and credential presence. Temporary source snapshots are discarded. Restarting uses the existing image and configuration. Use remove and run to build from changed sources.

If the process receives Ctrl+C during deployment, it attempts to remove only the in-progress deployment. In foreground mode after readiness, Ctrl+C stops the instance. With --ephemeral it also removes the instance. The default removal path preserves volumes. A process kill or daemon failure can prevent cleanup.

## Dockerfile subset

Use single-line FROM, RUN, COPY, CMD, ENTRYPOINT, WORKDIR, USER, LABEL, STOPSIGNAL, ENV KEY=value and EXPOSE instructions. Avoid parser directives, continuations, heredocs, RUN flags, mounts, network overrides, ADD, VOLUME, ONBUILD, credentials and variable substitution in ENV. The launcher forces UID 1000 regardless of USER. Expose one HTTP port or set start.port. The first numeric TCP EXPOSE is used unless overridden.

## Compose subset

Capsule deserializes Compose into a restricted model and creates the final containers directly through the Docker API. It never passes an untrusted file to compose up.

```yaml
services:
  web:
    build: .
    ports:
      - "127.0.0.1:8080:8000"
    environment:
      DEBUG: "false"
      DATABASE_URL:
```

One application may depend on [managed image-only services](services.md). Choose exactly one of image or build. The build context must be the current directory and the Dockerfile must be named Dockerfile. A command string or simple argument list is optional. Ports accept a single TCP entry in container, host:container or 127.0.0.1:host:container form. All published ports bind to IPv4 loopback. Environment entries accept scalar literals or keys requiring explicit runtime input. Other fields, substitutions, includes, extensions, multiple application services, volume declarations and external resources are refused.

## Configuration and state

The bundled [schema](capsule.schema.json) describes capsule.yaml versions 1 and 2. Point a YAML extension to the schema file with a relative path, as shown in [the example](../examples/hello/capsule.yaml). Policy validation also checks relationships that the schema cannot express.

The OS application data directory is resolved by the directories crate. `capsule config path` prints it. Set CAPSULE_HOME to an absolute, private directory to isolate an installation. Store it outside project sources. The instance registry stores metadata. Optional [Intelligence data](privacy.md) lives in a separate directory and includes a conversation and usage database. An instance name is locked for the duration of a mutating operation. Registry state is reconciled with Docker on list, status and stats. Offline status is UNKNOWN.

The default application budget is 1 GiB RAM, 1 CPU and 256 processes. The relay has its own budget of 64 MiB RAM, 0.75 CPU and 32 processes. Readiness uses HTTP GET / without proxies or redirects, accepts responses below 500 and times out after 60 seconds. A successful response proves reachability, not application correctness.

## Exit codes

| Exit | Code | Meaning |
| --- | --- | --- |
| 0 | success | The requested command completed |
| 1 | E_OPERATION, E_CANCELLED or failed checks | Operational failure, user cancellation or failed verification |
| 2 | E_INPUT, E_SOURCE, E_CONFIRM | Invalid arguments, source or missing confirmation |
| 3 | E_POLICY | A safety rule blocked the operation |
| 4 | E_DOCKER | Required local Docker tooling unavailable |
| 5 | E_SNAPSHOT, E_DETECT, E_PORT | Snapshot, detection or port error |
| 6 | E_ENV | Variable or credential error |
| 7 | E_BUILD | Docker image preparation failed |
| 8 | E_READY | HTTP readiness failed |
| 9 | E_MIGRATION | Managed target or migration failure |
| 10 | E_SERVICE | Service operation or readiness failure |
| 11 | E_AI | Provider, context, consent, budget or response validation failure |
| 12 | E_PATCH | Patch policy, fingerprint or verification failure |
| 130 | E_INTERRUPTED | Capsule received Ctrl+C during a cancellable operation |

Doctor and env check return their structured check results with ok=false on a failed check. Shell wrappers may translate signal exit codes.
