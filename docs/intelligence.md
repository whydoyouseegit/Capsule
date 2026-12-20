# Capsule Intelligence

Capsule keeps model inference optional. Ask a question from [Home](tui.md#ask-about-a-project) or run `cap ui --screen intelligence` for the dedicated conversation panel. From another management screen press `7` to open that panel. The existing run, inspect, init, logs and doctor workflows use deterministic checks unless explicitly extended with --ai. The optional components operate on a filtered snapshot and use the same launch policies as the original CLI.

## First use

```sh
cap ai providers
cap ai setup
cap ai status
cap ai models
cap ai test
cap ai usage
```

[Choose a provider](ai-providers.md) based on its availability and where it will process your data. A successful discovery check does not guarantee generation. The test command sends a synthetic question with no repository files. Verify your provider's billing and data policies first. You can run a one-off request with --provider. Identifiers are codex, claude, ollama, lmstudio, compatible, openai, anthropic and gemini.

Setup options include --provider, --model, --endpoint, --auth cli|keyring|none, --set-key, --timeout, --context-limit, --stream, --no-stream, --local-only, --max-output, --max-requests, --max-retries, --session-budget, --input-rate and --output-rate. Key entry is hidden and interactive. CLI providers use their own login. The settings file is stored under the intelligence directory inside the location printed by `cap config path`. A repository cannot set the provider or consent policy.

## Analysis

```sh
cap analyze ./examples/hello --json
cap explain-project ./examples/hello --output-file hello.md
cap inspect ./examples/hello --ai --show-context
cap init --ai
cap init --ai --scaffold
cap run ./examples/hello --ai --dry-run
```

Without a configured provider, analyze and explain-project report detected facts and suggested configuration. An enabled provider adds a separate interpretation. Output files use create-new semantics. Local evidence includes commands, runtime, services, ports and missing names. A failed detector can still supply a sanitized diagnostic. For multi-project trees use --path. Assisted recovery runs one application at a time.

An assisted init reviews a recognized plan or requests typed suggestions for an incomplete one. It verifies the proposed configuration against the bundled JSON Schema and policy, then repeats detection in a scratch directory. --scaffold includes a generated Dockerfile and .dockerignore where supported, and names-only .env.example where variables exist. When Dockerfile takes over the build, Capsule removes redundant build steps from the proposed YAML. Review the preview before saving. JSON or non-interactive use returns the preview without saving project files. Each approved file replacement is atomic. A later write failure can leave earlier saved files in place.

## Diagnose and discuss

```sh
cap doctor --ai
cap diagnose demo
cap diagnose demo --ai
cap logs demo --ai
cap ask demo "Where does this application open a database connection?"
cap chat demo --no-history
cap fix demo --patch-only
```

Local diagnosis includes live Docker state where available, health, exit and restart information, network attachment, resource use, service health, missing configuration, log signatures and loopback mistakes. A container health check is evidence of service readiness, not proof of an end-to-end application query. If the deployment no longer exists, diagnose can read the last failed assisted launch. Source data for an active recovered deployment uses the verified workspace while it is available. If a patch is reverted, its private source disappears but the running image can still contain that change.

`cap chat NAME` is read-only. Use /context, /files, /logs, /services, /model, /provider, /usage, /history, /clear, /help and /exit. The current conversation contributes up to four previous exchanges to a request. Previous sessions are viewable locally and are not automatically attached. Logs and resource observations are captured when opening chat. Reopen it for a fresh observation. Use [patch review](patches.md) for edits. Streaming adapters receive deltas. The terminal buffers a complete summary for redaction before displaying a draft on unkeyed connections. Keyed requests, JSON and CLI transports can wait for completion. Model evidence can be wrong even when it cites valid lines.

Home has a separate [command list](tui.md#try-a-local-project). Its `/analyze` uses local detection, while plain questions use the selected model after approval. Use `/ai setup` to configure access. Before approving a question, press `r` for the filtered payload. `/context` shows the most recent summary, and `/fix NAME` requests a proposal for a single instance. Apply and verify changes separately in Patches.

## Permissions and limits

The [context preview](context.md) lists measured bytes, files, log lines, redactions and an estimated token count. External disclosure requires a separate decision for each new operation. V shows the payload, Y permits that operation and N cancels. In automation the explicit pair --provider and --allow-send authorizes sending filtered data, including follow-up turns and retries. --yes cannot grant that permission. Review the destination before allowing it. For local inference use --local-only with a supported local server. --offline additionally prevents Git and Docker registry operations. There is no automatic cloud fallback.

Default budgets are 12 requests, 6,000 estimated context tokens, 2,048 output tokens, 120,000 session tokens, 90 seconds per request and zero transport retries. Allow at most three retries for transient errors. The context estimate uses three bytes per token. Session accounting reserves estimated input including instructions and schema plus the output allowance. Reported usage replaces that reservation when available. External CLI overhead can exceed the estimate. CLI output limits are checked after receipt, so budgets do not guarantee a monetary cap.

Usage records group requests, latency and available token totals by provider, model and project. Null or N/A means unavailable. Sums include only reported counts. For API providers, optional input and output rates are in the user's currency per million tokens. Estimates use the supplied rates with no discounts. No subscription price is inferred. --no-history suppresses conversation persistence. Usage, patch records and failure diagnostics are separate. See [retention](privacy.md).

```sh
cap ai config
cap ai history
cap ai history clear
cap ai disable
```

See [automatic recovery](automatic-recovery.md) and [troubleshooting](ai-troubleshooting.md).
