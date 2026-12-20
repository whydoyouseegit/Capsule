# Capsule 0.4.1 — Interactive Experience

- Preserve the 0.4 binaries as a measurement baseline. Add a terminal-only startup session with explicit classic fallback and versioned settings compatibility.
- Route typed commands through existing project analysis, lifecycle, service, credential, test and approval APIs. Keep untrusted text separate from executable operations.
- Add the Native theme, icon selection, a compact mascot, command and project completion, a bounded timeline, inline context review and model responses. Retain all Command Center pages with transient navigation.
- Validate the CLI, terminal restoration, Unicode, keyboard layouts, redaction, command approvals and narrow rendering. Exercise real PTY sessions and compare process CPU and memory against 0.4.0 using the same measurement harness.

### Source publication

- Import the workspace on top of the existing branded main branch. Preserve its commits, MIT text and WebP assets.
- Check staged file sizes and paths, scan for secrets, verify links and exercise the real CLI and pseudoterminal tests before pushing.
- Verify remote bytes, branch SHA and platform checks. Release archives are a separate manual or tag-triggered workflow. Do not publish a release as part of this import.

## Capsule 0.4.0 — Command Center

Keep CLI defaults, v1/v2 plans, instance records and optional AI compatible. Build a terminal client over the existing libraries. Never launch Capsule recursively. Use separate application data in tests.

| Phase | Delivery | Acceptance |
| --- | --- | --- |
| P0 | Diagnose Engine and WSL. Create capsule-tui with event handling, adaptive navigation, dashboard, lifecycle, live logs and terminal guard | Headless runs fail safely, unavailable services remain unknown, saved rows stay accessible, the terminal recovers on exit |
| P1 | Host and Docker metrics, launch wizard, environment review, project chat, patches, isolated tests, palette | Approvals cover real plans, secrets stay masked, test containers use no production data, patch verification records real outcomes |
| P2 | Mouse, themes, performance, snapshots, operator guides, Linux integration and manual archive workflows | Exercise PTY and TestBackend sizes, measure CPU and memory, check release metadata, both binaries, workspace formatting, lint, tests and build |

Windows preflight found VirtualMachinePlatform disabled and both WSL2 distributions stopped. Desktop's process is running but its engine is stopped. Leave OS and Docker settings unchanged. Record the separate Linux acceptance checks as pending until executed.

## Validation for 0.4

- The Windows release build, both isolated installation targets, workspace tests, noninteractive refusals, TestBackend sizes, ConPTY keyboard control, theme rendering and local wizard review were exercised. See the [validation record](docs/validation-0.4.md).
- Local Ollama recovery produced a private Node.js 22 edit and reverted it when the Docker check failed. The PTY test covers launch review and clean exit on both Windows binaries. CI includes the same navigation exercise.
- Exercise managed services including MongoDB, Next.js with PostgreSQL, isolated test databases, shell handoff, stream load, replacement rollback, automatic repair, rebuild and readiness on a disposable Linux engine.
- Before public beta, run the platform matrix, verify generated archives, review rollback and failure behavior with a reachable Docker daemon and check a consented model integration on a synthetic fixture.

## Historical 0.3.0 — Intelligence

Keep 0.2 deterministic behavior, existing service policies, instance rows and v1/v2 project configuration. Treat repository content and provider output as untrusted. Run all validation with temporary application data.

| Phase | Deliverables | Acceptance |
| --- | --- | --- |
| P0 | Opt-in provider registry, isolated CLI adapters, HTTP transports, secret filtering, budgeted context, explicit disclosure, strict proposals, analysis and failure evidence | Offline CLI still works, unapproved outbound requests fail closed, malformed proposals and credentials never enter the execution pipeline |
| P1 | Reviewable patches, rollback, bounded recovery, local diagnosis, chat, assisted init, usage and history | Original trees stay intact, changed inputs invalidate patches, new builds and readiness determine success, limits apply to retries |
| P2 | Further providers, streaming, Git timeouts, integration fixtures, CLI docs, CI | Exercise available real providers with synthetic content, document unavailable engines, run strict workspace checks and install both binaries in isolation |

## Validation for 0.3

See the [Windows validation record](docs/validation-0.3.md) for workspace checks, provider probes, privacy tests and isolated recovery. Keep the end-to-end Docker rebuild, readiness and service checks open until a Linux engine is available. Run them with reviewed fixtures and a loopback test provider. Do not send customer repositories to any model in CI.

## Historical 0.2.0 — Services & Automation

Preserve the 0.1 CLI and JSON-backed instance rows. Keep analysis separate from
execution. Use the existing ownership checks, internal bridge and foreground controller.

| Priority | Implementation | Acceptance criteria |
| --- | --- | --- |
| P0 | Share CLI entry between cap and capsule. Add service providers, PostgreSQL, authenticated Redis, environment dimensions, selection, compact output and lifecycle. | Both binaries install. Real fixture connections work, restart preserves data and credentials, failed launches release owned resources. |
| P1 | Add MySQL, strict v2 configuration, migrations, diagnostics and cache. | Validate old rows and configuration, restrict migration targets, measure cold and warm public inspection, prove offline misses fail closed. |
| P2 | Extend providers, workspace selection, controls, documentation, examples, completions and automation. | Exercise command parsing, registry of errors, service management, fixtures, CI and release installation. |

## Validation for 0.2

Use isolated application data, reviewed local fixtures and a disposable Docker
daemon when available. Inspect WEBGUARD before any execution. Use temporary
local credentials only and make no external site checks. Record skipped checks,
observed timings and known limits. Do not publish, push or edit shell profiles.

The [0.2 validation record](docs/validation.md) separates Windows workspace
checks, explicitly selected Docker tests, live application probes, cache timings
and unverified paths. P0 includes a real upgrade from an isolated 0.1.0 instance.
P1 includes a reviewed WEBGUARD launch with a managed database and migrations.
P2 adds the provider matrix and Linux CI. The hosted jobs have not been run.

## Historical 0.1.0 delivery plan

From repository to running application. One command.

| Priority | Work | Acceptance check |
| --- | --- | --- |
| P0 | Set up stable Rust workspace, local snapshots, policy, Docker build, launch and cleanup | A local HTML fixture serves a real request on loopback. Dry runs leave sources and Docker untouched. |
| P1 | Resolve GitHub sources and revisions, scan manifests, discover variables and provide a wizard | Detection is deterministic, selections are explicit, missing values block launch and secrets stay out of artifacts. |
| P2 | Store instance metadata in SQLite, implement lifecycle and reconcile with Docker | Operations check ownership, report actual state and leave unrelated resources alone. |
| P3 | Support Node, Python, Dockerfile, restricted Compose and capsule.yaml | Local fixtures exercise generated and custom builds, config precedence, monorepos and refusal paths. |
| P4 | Finish terminal and JSON output, diagnostics, documentation, CI and regression tests | Formatting, strict Clippy, workspace tests and release build pass. Record any unavailable integration checks. |

## Validation

Use only reviewed local applications for execution tests. Exercise interrupted startup,
failed builds and port collisions. Check Docker for leftover resources. Keep Docker
integration tests separately selectable on machines without a daemon. Test inspection
without Docker or a credential service. Publish no artifacts or Git changes automatically.


## Local verification record

Windows x86-64, Rust stable 1.100.1, Docker CLI 29.4.2 and a disposable Alpine
Linux guest running Docker Engine 28.3.3. The guest used software CPU emulation.
A local QEMU test setup connected the Windows binary to the guest using a named
pipe and loopback forwarding. Capsule does not install or manage QEMU.

| Area | Observed result |
| --- | --- |
| Workspace | Formatting, strict Clippy, 30 ordinary tests and the release build passed. |
| Live Docker | Four separately selected integration tests passed on Windows. The suite exercised static HTML, Express, Vite, FastAPI, Flask, Dockerfile, Compose, readiness, lifecycle, missing values, busy ports, build failure and resource ownership. |
| Interrupts | Ctrl+C during image preparation and during HTTP readiness triggered cleanup. The readiness interruption returned exit code 130 and the Docker inventory matched its baseline. |
| GitHub | Inspection by branch and dry run by short SHA resolved the same full commit. No third-party project was executed. |
| Environment | Tested interactive editing, generation, hidden entry, OS vault readback, replacement, removal and absence of a control value in CLI output and the SQLite file. |
| Terminal | Verified shell UID 1000, foreground interruption and ephemeral cleanup in a Windows pseudoterminal. |
| Distribution | Installed into a temporary Cargo root. Checked the schema against the example, test configuration and README. |

The full Docker suite preceded the last foreground, graceful removal and status
refinements. Follow-up live checks exercised those paths. Native Linux and macOS
clients, the hosted CI matrix, interactive browser opening, and actual Next.js
and Yarn launches remain unverified. Next.js and Yarn detection have local tests.
