# Intelligence troubleshooting

| Symptom | Checks and recovery |
| --- | --- |
| AI disabled | Use cap ai providers, select a provider with cap ai setup, then run cap ai test. Ordinary launches do not require setup |
| E_AI | Use cap ai status and cap ai models. Check that the selected model supports constrained JSON. Consult cap explain E_AI |
| Unknown CLI capability | Check codex exec --help or claude --help. Upgrade externally if the required isolation flags are missing |
| Missing key | Unlock the OS credential store. Use cap ai setup with --set-key in an interactive terminal. Never paste secrets into commands |
| Disclosure blocked | Review with --show-context in a terminal. For an authorized unattended external call, explicitly provide both --provider and --allow-send |
| Local model unavailable | Check installed model IDs and loopback endpoint. Install a local model yourself or select another local server. No cloud fallback occurs |
| Output limit or malformed JSON | Try a model with stronger structured output support. Reduce --context-limit or increase --max-output at setup. Invalid responses never become approved actions |
| Unexpected citations | Verify the actual source revision. Capsule checks simple file and line references in the evidence list against disclosed lines, but cannot verify the meaning of claims |
| E_PATCH | Use cap patch show and compare the latest source. A changed input requires a new proposal. Preserve private edits before reverting |
| E_DOCKER | Use cap doctor and docker version. The engine is required to verify a repair. An unavailable daemon leaves the patch unverified or rolled back |
| Git timeout | Review network availability and the time limits in the [cache guide](cache.md). Use --offline for an existing cached revision |

For a support report include the Capsule version, error code, selected provider type and a minimal synthetic example. Remove project paths, source excerpts, keys, logs and personal information. See [privacy](privacy.md).
