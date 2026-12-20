# Command Center validation

Local checks on Windows 11 x86-64, December 20, 2026. Rust stable 1.100.1, MSVC target. This record covers a development checkout of 0.4.0. No release or CI run was published.

## Build and regression checks

| Check | Local result |
| --- | --- |
| `cargo fmt --all` and `cargo fmt --all --check` | Completed |
| `cargo clippy --workspace --all-targets -- -D warnings` | Passed |
| `cargo test --workspace` | 143 passed, 0 failed, 12 ignored. The passing tests include 33 in capsule-tui |
| `cargo build --release` | Both Windows executables built, 23,886,336 bytes each |
| `cargo install --locked --offline --path crates/capsule-cli` with a separate root | Installed both names. Each reported 0.4.0 |
| Smoke checks | Offline static site inspection, managed FastAPI/PostgreSQL dry run, theme discovery and headless UI refusal worked |
| Local archive smoke test | Created a Windows ZIP with both binaries, LICENSE and README, verified the SHA-256 file, extracted it and ran both version checks |
| Workspace metadata | 11 crates, Edition 2024, MIT, version 0.4.0 |

An early Windows debug build overflowed its stack during shell completion generation. Moving generation to a blocking worker and bounding the dispatcher future fixed the regression. The existing suite exercises Bash, Fish, PowerShell and Zsh generation. New tests include legacy instance data, isolated test plans, secret filtering before log buffering, AI disclosure and streaming, cancellation, stale selection protection, split diff alignment and keyboard layout handling.

## Terminal exercise

The [gallery](tui.md#screen-gallery) contains SVG reproductions of actual terminal cells captured using Windows ConPTY, pywinpty and pyte. The test used separate local application data with no registered instances. Measurements and times depend on the machine. The captures use live host samples. No demonstration containers were inserted.

- Navigated all nine screens, resized to 80×24, 100×30, 120×35, 160×45 and 200×60, and opened help. The Ratatui TestBackend suite also exercises a zero-sized frame, 1×1 and 60×12.
- Opened a project wizard with the local FastAPI example. Selected PostgreSQL 17 with persistent storage. The review showed a managed DATABASE_URL, a loopback port, resource limits and a build network warning. Exited before starting the deployment.
- Verified command palette opening with Ctrl+P, mouse navigation to Services and live Midnight preview. ConPTY translated control characters through the Russian keyboard layout during the initial run. Added a narrow shortcut mapping and rechecked Ctrl+C with both executables.
- A separate test session opened a temporary SQLite registry with two synthetic legacy instances. The selected application had no services. The add-service confirmation targeted that application, stale running state appeared as Unknown, and a synthetic secret was absent from captured terminal output during input and diff review. No replacement was authorized.
- Both Ctrl+C and q ended idle sessions with exit code 0. Captured the alternate-screen exit and cursor-show sequences. Terminal recovery after an actual Docker shell, forced process termination and real host crashes was not exercised.

### Idle process samples

Measured process working set with psutil every second, plus process user and kernel CPU time across the interval. One fully busy logical core represents 100%. The host had 20 logical processors. No keyboard activity occurred during sampling. The host terminal, Python harness and Docker processes were excluded.

| Build and view | Seconds | Mean CPU | Working set min / mean / max |
| --- | ---: | ---: | --- |
| Final Windows release, cap.exe, Dashboard, 120×35, default settings | 20.000 | 1.2% | 19.96 / 19.98 / 20.00 MiB |
| Service selection build, cap.exe, Dashboard, 120×35, default settings | 20.000 | 0.6% | 20.30 / 20.43 / 20.48 MiB |
| Before the service selection fix, cap.exe, Dashboard, 120×35, default settings | 50.016 | 0.8% | 20.14 / 20.29 / 20.33 MiB |
| Earlier 0.4 capsule.exe, Dashboard, 100×24, Midnight, animations and mouse disabled | 75.031 | 1.1% | 19.89 / 32.24 / 37.99 MiB |

Docker Engine was unreachable and AI was disabled. The samples have different conditions and cannot establish the effect of animations or predict log-stream performance.

## Windows Docker preflight

Docker CLI 29.4.2 and Compose v5.1.3 were present. The selected context was desktop-linux. Both the default and Desktop Linux named pipes were present. No DOCKER_HOST or DOCKER_CONTEXT override was set. Desktop processes were running. A normal startup request reported that the application was already running. The backend stayed stopped. Server version probes timed out or returned HTTP 500. Linux container mode could not be verified.

The Docker helper service was stopped with manual startup. WSLService was running. Ubuntu and docker-desktop were both stopped WSL 2 distributions. Windows reported the WSL feature enabled and VirtualMachinePlatform disabled. Desktop reported a virtualization error. The hypervisor-present flag and processor virtualization flags differed. Firmware settings remain undetermined. No OS, Docker or WSL configuration was changed. See [the Windows operator guide](docker-windows.md).

## Local model and rollback

Ollama 0.40.15 was available with an empty default catalog. A separate loopback-only process used a test model directory and cloud inference disabled. The model weights for `qwen2.5:3b` were downloaded before the offline tests. All subsequent requests used `--offline` with that local provider. Only the synthetic unsupported-node fixture was used.

| Real request | Result | Input / output tokens |
| --- | --- | ---: |
| `cap ai test` | Valid structured reply | 219 / 19 |
| Runtime recovery | Proposed Node.js 22, matching the package manifest | 663 / 122 |
| Intelligence question after reviewing context | Discussed the version mismatch and cited project files | 564 / 112 |

The initial fixture requested Node.js >=999 in .nvmrc. The provider proposed a version 2 capsule.yaml setting Node.js 22. Capsule applied the validated patch to a private copy. Attempt two reached the Docker check with a deliberately absent test pipe, returned E_DOCKER and reverted the proposal. Patch history recorded failed verification. All original file hashes matched. There was no image build, project test execution or HTTP probe. This is a rollback test with a real provider.

The [context preview](screenshots/ai-preview.svg) listed three files, 1,308 bytes and 436 estimated tokens. A synthetic marker in an excluded .env file did not appear in CLI output, the captured terminal stream or the test data directory used by Capsule. The [reply reopened from history](screenshots/ai-reply.svg) paraphrased the invalid constraint as greater than 999, losing the equality. Review model advice against local evidence. The [patch viewer](screenshots/ai-patch.svg) showed the reverted private edit with missing build, test and HTTP results.

The [repeatable PTY smoke test](../tests/terminal_session.py) also passed for both installed names and the extracted ZIP binaries on Windows. The test only reviews an offline launch plan. The macOS and Linux PTY jobs remain unexecuted.

## Outstanding acceptance work

- **11 Docker tests ignored on Windows.** The Linux workflow includes the application suite, automatic recovery with a test-only loopback provider, and project tests against a new disposable PostgreSQL instance. The Unix-only SIGINT case is excluded at compile time on Windows.
- **One live Codex test ignored.** No external inference request was sent for this validation. The separate real Ollama exercise covered a private change and rollback before Docker startup.
- MongoDB, Next.js with PostgreSQL, actual service persistence, container shell handoff, isolated project tests, high-volume Docker logs and live resource graphs still require a functional daemon. A detected test runner must be installed in the application image.
- Run the separate Linux Docker workflow and the three-platform CI matrix. Check archives on each platform and run a synthetic AI recovery exercise with both live inference and a reachable Docker daemon before inviting public beta users.
