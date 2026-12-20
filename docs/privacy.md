# Intelligence privacy

Use the deterministic commands without AI when the project must stay private. Before using a provider, review its endpoint, authentication, installed extensions and data policy. A locally installed CLI can be a cloud client. Use `--local-only` for supported local endpoints. A loopback address cannot prove that the local server itself avoids forwarding requests. Verify its configuration and use host network controls when stronger isolation is required.

## What may leave the machine

The model needs the task, selected [project context](context.md), structured output instructions and relevant conversation details. Source excerpts, file names, dependency names, service names, environment variable names and diagnostic messages can be confidential even after filtering. Inspect the preview. Exclude sensitive paths using `.capsuleignore`. Avoid including credentials in questions or command arguments. Your shell may keep its own history.

The scrubber removes known sensitive runtime values supplied by the caller and scans for credential assignments, database URIs, bearer and basic authentication, cookies, session identifiers, private key blocks and recognizable provider tokens. It also removes terminal controls. The redaction count reports mask markers in the final payload. Filtering may hide useful text. It may also miss unusual encodings, fragmented values, unknown formats or material already present in an upstream log. Treat every preview as sensitive.

On [Home](tui.md), each question has its own approval. A comparison shares one context budget across all mentioned instances. Capsule gathers known runtime values from each selected instance for redaction across the combined request. If the required values cannot be recovered, the request stops. A mention selects context and grants no permission to transmit it. Press `r` in the review to inspect the filtered payload, including any earlier exchanges. Declining with `n` discards the pending request.

## Retention and access

The Home prompt keeps up to 100 eligible inputs in session memory, including ordinary questions. It skips common sensitive patterns and assignments. Unrecognized private information may still appear in recall. `/history` and `Ctrl+R` access this list. `/clear` and `Ctrl+L` clear the visible transcript only. Closing the session discards the in-memory list.

Turn off **Chat history** in Settings to omit new UI conversations from saved chat history. Follow-up questions can still use recent exchanges in memory. Up to four previous exchanges can appear in the next review for the same project selection. Switching the Home provider or changing the set of mentioned projects resets this follow-up context.

Use `--no-history` to omit a conversation from local history and `cap ai history clear` to clear stored conversations. Use `cap ai disable` to disable the configured integration. History controls do not erase provider-side records, exported files, patches, usage accounting, Git snapshots or Docker logs. API credentials belong in the operating system credential store. Existing CLI login sessions are managed by their own applications. Never send provider authentication files to support.

Review the [security policy](../SECURITY.md) for runtime environment exposure and the [provider guide](ai-providers.md) for integration-specific restrictions.
