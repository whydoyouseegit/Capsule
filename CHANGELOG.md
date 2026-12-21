# Changelog

## 0.4.1 — Interactive Experience

- Added a Home session with a multiline command prompt, slash completion, project mentions and searchable session history. Bare `cap` and `capsule` open the interface on eligible terminals. `--classic` prints the compact guide.
- Kept the Command Center screens and moved navigation out of the default dashboard layout. `cap ui --screen dashboard` opens the summary directly.
- Added inline project inspection, launch review, real stage updates, cancellation, output copying and retries for eligible operations.
- Added optional questions and comparisons in Home. A review precedes each request. `/fix` can propose a patch for one application. Applying it requires a separate decision.
- Added the Capsule Native palette, optional pixel mascot and five icon modes. Existing palettes and custom theme files remain supported.
- Added issue and pull request templates, a community code of conduct and version-checked archive and checksum jobs. Published native builds for five platforms, a standalone Windows executable and user installers with SHA-256 checks.

## 0.4.0 — Command Center (unreleased)

- Added `cap ui`, `cap tui`, `capsule ui` and `run --ui` with nine keyboard and mouse accessible screens, a searchable command palette and a terminal guard.
- Added a reviewable project wizard, application and service controls, staged environment replacement, browser and terminal handoff.
- Added bounded host and Docker graphs, a streaming log viewer, log redaction and selectable context for optional Intelligence requests.
- Added theme commands, eight built-in palettes, TOML overrides, reduced motion and keyboard-only operation.
- Added isolated project test discovery, execution and watch mode, plus patch rejection, verification and sequence export.
- Kept the selected parent when adding its first service. Refused changes if the deployment was replaced during editing.
- Preserved older instance records with optional launch metadata. Added Windows WSL 2 prerequisite checks to doctor.
- Added real PTY smoke tests for both executables, terminal snapshots, a Windows validation record, Linux Docker test coverage and a manual artifact workflow with SHA-256 checksums. No release has been published.

## 0.3.0 — Intelligence (unreleased)

- Added optional CLI and HTTP providers, explicit context disclosure, model discovery and local-only inference.
- Added deterministic checks and provider-assisted project analysis, instance questions, chat, logs, setup and diagnostics.
- Added a budgeted source index, credential filtering, conversation controls and per-model usage reporting.
- Added structured repair proposals, private patch workspaces, unified diff export, rollback and bounded retries.
- Added configurable Git connection and operation time limits with cancellable retries.
- Retained version 1 and 2 configuration and the existing instance database format. AI storage is separate.

## 0.2.0 — Services & Automation

- Added a shared CLI entry point for cap and capsule, compact plans, completions, attached controls and error explanations.
- Added service detection with evidence, six providers, private DNS aliases, authenticated health checks and persistent volume ownership.
- Added version 2 configuration, managed environment references, independent sensitivity and requirement metadata, and opt-in migrations.
- Added revision-aware GitHub snapshot caching, content-based analysis caching, offline image reuse and diagnostics.
- Preserved version 1 configuration, instance metadata and command aliases. Added service fixtures and live Docker tests.

## 0.1.0

- Added local and public GitHub source snapshots, revision selection, monorepo discovery and dry-run plans.
- Added deterministic Node.js, Python, static site, Dockerfile and restricted Compose analysis.
- Added generated Dockerfiles, resource policies, internal networking, loopback access and HTTP readiness checks.
- Added a SQLite instance registry, lifecycle commands, resource statistics and OS-backed environment management.
- Added capsule.yaml, editor schema, project initialization, diagnostics, JSON output and local test fixtures.
- Added Windows, Linux and macOS CI checks and an opt-in Docker suite.
