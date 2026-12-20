# Intelligence validation on Windows

These observations were collected on Windows x86-64 on 2026-12-20 with Rust 1.100.1, isolated Capsule storage and synthetic applications. They describe this checkout. Network services, model responses and timings can vary.

## Release checks

| Check | Result |
| --- | --- |
| `cargo fmt --all` and `cargo fmt --all --check` | Passed |
| `cargo clippy --workspace --all-targets -- -D warnings` | Passed |
| `cargo test --workspace` | 94 passed, 0 failed, 11 ignored |
| `cargo build --release` | Passed. Each Windows executable was 14,853,120 bytes |
| `cargo +stable install --offline --locked --path crates/capsule-cli --root <temporary-root> --target-dir target` | Installed both names. Replacing the temporary installation also passed. Both reported 0.3.0 |

The test count excludes the manual provider sessions below. The default suite skips one opt-in Codex test and ten Docker tests. The Codex probe was run separately. No CI jobs were triggered.

## Live inference

- Codex CLI 0.179.0 used its existing ChatGPT login. The [isolated probe](codex.md) returned `{"answer":5}` with 7,397 input and 15 output tokens. A separate three-file synthetic request identified a conflict between the Node version file and the manifest and proposed Node.js 22. Reported usage was 8,074 input, 172 output and zero cached tokens in 11.837 seconds.
- Ollama 0.40.15 ran on a dedicated loopback port with cloud use disabled. The small qwen2.5:0.5b model handled a short test but sometimes returned invalid or oversized results for longer tasks. qwen2.5:3b returned a structured analysis of the hello example, wrote a Markdown report through Capsule and answered questions about a saved failed launch. The final installed CLI's connectivity test returned “Capsule is ready.” with 219 input and 19 output tokens. Local inspect succeeded. After disabling AI, offline analysis through the other executable still returned the detected project.
- Ollama's OpenAI-compatible endpoint returned a model list and a structured response. Missing token counts appeared as unavailable. This exercised the compatible transport with a local server.
- Claude Code 2.1.190 was present without an authenticated session. LM Studio was unavailable. No generation was attempted with those providers or the hosted OpenAI, Gemini and Anthropic APIs. No private checkout was supplied to an external model.

The model can misinterpret files or invent references. One local response cited a line outside the supplied excerpt. The CLI now drops unsupported direct file-and-line citations. It cannot verify every natural-language assertion.

## Changes and rollback

- The Codex runtime diff passed `git apply --check` on a fresh fixture. After applying the export to that copy, inspection selected Node.js 22, npm and port 3000. The CLI's private application attempt rolled back when Docker verification failed.
- Ollama suggested the same runtime for the unsupported Node fixture. Automatic recovery changed a private snapshot. Attempt two reached the Docker requirement check. The test deliberately selected a missing daemon pipe and verified rollback. The original source remained unchanged. Neither run established a successful application build.
- Deterministic tests exercised runtime, existing script, port and working-directory corrections, invalid targets, stale input, repeated failures and rollback. Mock transports are confined to tests.
- Interactive assisted init created capsule.yaml, Dockerfile, .dockerignore and .env.example after approval in a disposable FastAPI project. A subsequent dry run with managed PostgreSQL passed.

## Privacy and compatibility

Four synthetic values were placed in a selected source file, an environment file and an ignored file. Local inference received two filtered files, 1,035 bytes and two redactions. A UTF-8 and UTF-16LE search of 20 local state and output files, including history, SQLite and reports, found no canary matches. Clearing four recorded turns returned an empty history. These checks cover specific inputs. Review context before sending it.

A version 2 SQLite fixture preserved instance metadata, its managed database volume reference, saved key names and a retained volume entry across reopening. A local Git test moved between two real commits and preserved the previous cache after a failed transfer. Live upgrade of a running container was not tested.

## Outstanding platform checks

Docker CLI 29.4.2 found the desktop-linux context. Engine access timed out. WSL reported no running distributions. No Docker Desktop, WSL or system settings were changed. The nine existing Docker tests including MongoDB and the new end-to-end Docker recovery test remain pending. The [Linux job](../.github/workflows/docker-tests.yml) includes both suites, with a loopback test provider for recovery. Native Linux and macOS builds were not run here. A successful build, service connection, HTTP probe and cleanup still require a working engine.
