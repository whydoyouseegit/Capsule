# Codex CLI

Capsule can use an existing official Codex login through [non-interactive mode](https://developers.openai.com/codex/noninteractive/). It runs the CLI as a subprocess. The CLI handles sign-in and provider communication. Capsule does not read authentication files, copy session tokens, edit Codex configuration or provide a separate subscription.

## Check the installed version

```sh
codex --version
codex --help
codex exec --help
codex login status
cap ai status --provider codex
```

Sign in with the official CLI if required. Confirm your preferred authentication mode there before approving a request. A cached API-key login may incur charges. Capsule checks the login status without displaying account details.

```sh
cap ai setup --provider codex --auth cli
cap ai test
cap ai usage
```

The test sends a synthetic request and may consume quota. Use `--model <id>` only for an identifier supported by your installed CLI and account. When omitted, the CLI selects its default with user configuration ignored.

## Execution boundaries

- Capsule resolves an installed executable outside the project. On Windows it can find the native executable bundled in the npm installation. It avoids PowerShell and CMD shims.
- Generation runs in a new temporary directory containing the output schema. The prompt travels through stdin. The original workspace is never passed as a working directory, mount or additional directory.
- The [CLI flags](https://developers.openai.com/codex/cli/reference/) require read-only sandboxing, no approvals, no daemon, ephemeral execution, ignored user configuration and rules, and no subagents. Capsule disables shell execution, image viewing, plugins, hooks, browser and computer access, web search and related features through per-run [settings](https://developers.openai.com/codex/config-reference/).
- The adapter reads the completed agent message and available usage counters from JSONL. It rejects unexpected operations, missing completion and malformed output. Raw CLI diagnostics are withheld to avoid leaking sensitive data.
- The subprocess is still installed software running under your account. Use a trusted installation. Managed policy and provider-side retention can apply independently of Capsule history.

The installed Codex CLI 0.179.0 handled a synthetic structured request using an existing ChatGPT login during development. A different CLI version can expose different isolation controls. If required options are absent, update the official CLI or select [Ollama](ollama.md). Capsule never retries with weaker permissions.

## Optional developer check

With explicit permission to use a ChatGPT session, run the isolated transport probe.

```sh
cargo test -p capsule-ai codex_chatgpt_structured_probe -- --ignored --nocapture
```

This opt-in test checks the reported login method, sends only a fixed arithmetic question and verifies the response schema and token accounting. It runs outside normal test selection.
