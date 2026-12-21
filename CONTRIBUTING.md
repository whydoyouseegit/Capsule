# Contributing to Capsule

Please follow our [code of conduct](CODE_OF_CONDUCT.md). Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md).

## Command Center development

Keep the UI in `capsule-tui` and reuse the core operations. Keep Docker calls, provider I/O and disk scans away from rendering. Include a keyboard path for each mouse action. Recheck confirmations after changing selection or focus. When adding a slash command, update the completion catalog, typed dispatch, [session reference](docs/tui.md) and tests. Verify pasted text cannot authorize an action and that the composer keeps ordinary typing separate from screen shortcuts.

```sh
cargo test --locked -p capsule-tui
cargo test --locked -p capsule-cli --test center --test project_tests
cargo test --locked -p capsule-cli --test project_tests -- --ignored --test-threads=1
```

The last command needs a disposable Linux Docker host. See [project tests](docs/project-tests.md). For intentional visual changes, set `CAPSULE_UPDATE_SNAPSHOTS=1` for the dashboard snapshot test only, review the resulting text and rerun without the variable. Test 80×24, 100×30, 120×35, 160×45 and 200×60, plus very small windows, no color and an unavailable daemon. Check clean exit in a real terminal and never record a private project, absolute user path, API key or credential in documentation.

### Real terminal check

After building the release binaries, run the following in a Python 3.11 virtual environment. The PTY dependencies are for testing only.

```sh
python -m pip install -r tests/requirements-pty.txt
python tests/terminal_session.py
```

An optional argument points at a directory containing both executables. The test opens each in a pseudo-terminal with a separate data directory. It checks observed terminal cells, exit status, cursor visibility and alternate-screen sequences. For manual checks include a fresh Home session, saved screen preferences, `--classic`, CLI output in a pipe, keyboard layouts and narrow windows. See [terminal compatibility](docs/terminal-compatibility.md).

## Workflows

- [CI](.github/workflows/ci.yml) runs formatting, Clippy, workspace tests, release builds, private installation and terminal checks on Windows, Linux and macOS.
- [Docker integration](.github/workflows/docker-tests.yml) runs the ignored Docker suites serially on a Linux runner for branch pushes and manual dispatch. The recovery test uses a loopback test provider.
- [Release archives](.github/workflows/release.yml) builds for Windows x64, Linux x64 and ARM64, and both Intel and Apple silicon Macs. A manual run builds and checks the artifacts without publishing anything.

### Publishing a stable version

1. Bump the workspace and lockfile versions together and update the changelog. Check CI and Docker integration on the intended revision.
2. Choose one trigger. Push a matching tag such as `v0.4.2`, or update [the release request](.github/release-version) on `main` to that exact tag in a separate commit. The latter creates the tag at the commit that requested publication.
3. Review the [release run](https://github.com/whydoyouseegit/Capsule/actions/workflows/release.yml). Each runner checks both executables, tests the installer against a local archive and inspects a sample project. The publishing job runs only after the platform checks and SHA-256 verification pass. Existing releases are never overwritten.
4. Check [the latest release](https://github.com/whydoyouseegit/Capsule/releases/latest) and [the download page](https://capsule.daxynpao.com/#docs/install). Keep the filenames stable. The website and installers use `releases/latest/download/`, and updates depend on the filenames in `SHA256SUMS`.

## Intelligence development

Keep normal workspace tests deterministic. Use temporary application directories, synthetic fixtures and a test-only loopback provider. Do not rely on account state or send a checkout, production content or real credentials to a provider. Mock tests verify orchestration. List live model and Docker outcomes separately in verification notes.

```sh
cargo test --locked -p capsule-ai -p capsule-context -p capsule-patches
cargo test --locked -p capsule-cli --test intelligence --test ai_docker
cargo test --locked -p capsule-cli --test ai_docker -- --ignored --test-threads=1
```

The last command needs a disposable Docker daemon and registry access. It exercises a real failing application with a simulated provider. Avoid blanket workspace `--ignored` runs because the opt-in Codex probe contacts a real account. Run it only with explicit authorization and verified login. CI does not supply AI credentials.

Use stable Rust with rustfmt and Clippy. Work from the workspace root. Changes to behavior should include a small local fixture or a regression test. Keep CLI prompts in capsule-terminal, command parsing in capsule-cli and domain logic in libraries.

Providers belong in `capsule-services`. Keep Docker API calls in `capsule-runtime` and high-level state transitions in `capsule-core`. New serialized fields on deployments require defaults and an upgrade test with a 0.1 payload. Keep both binaries on one entry point. Test a private installation with `cargo install --locked --path crates/capsule-cli --root ./target/local --target-dir target`.

## Local checks

```sh
cargo fmt --all
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release
```

The standard suite uses local files, temporary directories and loopback port checks. It does not require Docker, GitHub or a credential service. Windows and Unix have different signal handling and file semantics. Keep platform-specific code small.

## Live Docker suite

Review [the fixture code](tests/fixtures) and use a dedicated, local Linux Docker engine with a working loopback interface, current Docker CLI, BuildKit, curl and network access to the relevant registries. Run the tests serially because resource snapshots span the daemon.

```sh
cargo test -p capsule-cli --test docker -- --ignored --test-threads=1
```

To run only the lifecycle, preflight and failure checks, append `--skip framework_readiness` to that command. The Unix interruption test sends SIGINT to its own Capsule process. All projects are local. Only the framework tests install package dependencies. Expect pulls and build cache use. The suite does not prune global Docker state.

## Pull requests

- Explain the user-visible behavior and remaining limitations.
- Keep generated project files out of original repositories except for explicit init.
- Update the schema, command help and documentation with configuration changes.
- Avoid host shell interpolation, raw build logs and secret-bearing snapshots.
- Include test commands, host OS and the Docker integration tests actually run.
- Submit security concerns privately as described in [SECURITY.md](SECURITY.md).


Use an isolated daemon for service tests. The failure test deliberately retains a labeled volume. Dispose of the test daemon after the run. Review any new migration fixture and verify that it cannot use production resources. Run `cargo test -p capsule-cli --test automation` for offline regression coverage. Include real timings, the commit, the platform and any skipped suites with performance changes.
