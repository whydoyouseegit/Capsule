# Choosing an AI provider

Capsule does local analysis first. A provider receives a bounded, filtered request only for a requested AI operation. Model discovery is a separate operation. It can contact configured endpoints, even when there is no project to analyze. CLI status probes run version, help and login checks in a temporary directory.

```sh
cap ai providers
cap ai setup
cap ai status
cap ai models
cap ai test
cap ai usage
cap ai disable
```

Setup stores one active configuration. The key prompt uses the OS credential store, scoped to the provider and endpoint. Use `--set-key` in an interactive terminal to replace a key. Keys do not belong in endpoint paths, model names, shell arguments or environment files. A CLI login and a paid API key are separate kinds of authorization. Disabling AI leaves credentials in their respective stores.

## Transport matrix

| Identifier | Authentication | Discovery and generation | Streaming |
| --- | --- | --- | --- |
| [codex](codex.md) | Existing Codex CLI login | Native executable, capability probes, JSONL, output schema and final message | Completed message |
| [claude](https://code.claude.com/docs/en/cli-reference) | Existing Claude Code login | Native executable, auth status, safe print mode and JSON schema | Completed structured result |
| [ollama](ollama.md) | Local server, optional key | Local tags and model metadata, schema-constrained chat | NDJSON |
| [lmstudio](https://lmstudio.ai/docs/developer/openai-compat/structured-output) | Local server, optional key | OpenAI-compatible models and structured chat completions | Server-sent events |
| [compatible](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create/) | Optional bearer key | Configured API base plus `/models` and `/chat/completions` | Server-sent events |
| [openai](https://developers.openai.com/api/docs/guides/structured-outputs) | API key | [Models](https://developers.openai.com/api/reference/resources/models/methods/list/) and Chat Completions with strict JSON schema | Server-sent events, usage requested |
| [anthropic](https://platform.claude.com/docs/en/build-with-claude/structured-outputs) | API key | [Models](https://platform.claude.com/docs/en/api/models/list) and [Messages](https://platform.claude.com/docs/en/api/messages/create), [API version 2026-10-21](https://platform.claude.com/docs/en/api/versioning) | [Message events](https://platform.claude.com/docs/en/build-with-claude/streaming) |
| [gemini](https://ai.google.dev/api/generate-content) | [API key](https://ai.google.dev/gemini-api/docs/api-key) | [Models](https://ai.google.dev/api/models) and GenerateContent with [JSON schema](https://ai.google.dev/gemini-api/docs/structured-output) | Server-sent events |

A working discovery request proves only that the endpoint returned a model list. A model can still lack structured output, streaming, quota or permission. The adapters read the first model page and filter unsupported identifiers. The supported Codex and Claude Code command sets expose no reliable model-list command. Use the CLI default or an explicit model ID. An empty list for these CLIs is intentional.

The Claude Code adapter requires `--safe-mode`, `--tools ""`, `--strict-mcp-config`, `--permission-mode dontAsk`, `--no-session-persistence` and schema support. Keep the official CLI installed outside project folders. CLI credentials are resolved by the executable. Capsule strips API key, Docker and SSH environment variables before launching it. Administrator-managed CLI policies may still apply.

## API setup

Choose a model available to your account. Replace the bracketed fields below. The interactive key prompt appears when keyring authentication is selected and no key is saved.

```sh
cap ai setup --provider openai --model <model-id> --set-key
cap ai setup --provider compatible --endpoint <https-api-base> --model <model-id> --auth keyring
cap ai setup --provider lmstudio --model <local-model-id> --local-only
```

Custom URLs must point to the API base, including any version suffix. For LM Studio the default is `http://127.0.0.1:1234/v1`. A compatible server must accept Chat Completions, a JSON schema response format and a generation limit. Use `--no-stream` if it does not support streaming. HTTP authentication uses headers. Redirects and system proxies are disabled. Non-loopback endpoints require HTTPS. No alternate provider is tried on failure.

Local-only operation accepts Ollama and LM Studio at loopback addresses. A generic compatible endpoint can relay requests elsewhere, even on localhost, so it remains subject to external disclosure rules. Only use a local server you control. Capsule cannot independently verify its network behavior.

## Limits and reporting

Set `--timeout`, `--max-requests`, `--max-output`, `--max-retries`, `--session-budget` and `--context-limit` during setup. These limits cover Capsule operations. CLI internals, hidden provider instructions and server-side billing can add usage. For CLIs, Capsule checks the completed output against its budget. Cancellation terminates the client request or its child process. The provider might finish work it already accepted.

HTTP generation uses an explicit token cap. Each HTTP response or CLI transcript also has a 4 MiB transport cap. Usage depends on the selected API. Missing counters appear as N/A. Cache reads, thought tokens and provider overhead can make totals differ from visible content. For API price estimates, provide numeric `--input-rate` and `--output-rate` per million tokens in the same currency. Pricing tiers, discounts and CLI subscriptions require separate accounting.

Use [the privacy guide](privacy.md) before sending project data. See [AI troubleshooting](ai-troubleshooting.md) for availability and validation failures.
