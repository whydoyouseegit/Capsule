# Local inference with Ollama

Start Ollama yourself and install a model appropriate for your machine. Capsule does not start the service or download model weights. Verify the local catalog before selecting a model.

```sh
ollama list
cap ai models --provider ollama --local-only
cap ai setup --provider ollama --model <installed-model-id> --local-only
cap ai test --local-only
cap analyze . --provider ollama --local-only --show-context
```

Replace `<installed-model-id>` with a name returned by discovery. For a different port, set `--endpoint` during setup to the loopback base URL without an API suffix. Capsule defaults to `http://127.0.0.1:11434`. It rewrites localhost to the IPv4 loopback address and also accepts IPv6 loopback.

## Model selection and privacy

Capsule reads [installed tags](https://docs.ollama.com/api/tags) and checks model metadata with [the show endpoint](https://github.com/ollama/ollama/blob/main/api/client.go) before including the prompt in a [chat request](https://docs.ollama.com/api/chat). It excludes names containing cloud, refuses remote upstream metadata and requires local model information. An unavailable or incompatible model stops the operation.

[Ollama cloud models](https://docs.ollama.com/cloud) can use remote infrastructure behind a local address. Use installed local weights on a server you control. A loopback check cannot certify the behavior of another process. Local-only applies to inference. Cloning a public repository and pulling Docker images have separate network requirements. Use a local source and `--offline` when you also need to prevent those operations.

## Output and troubleshooting

The adapter requests [structured outputs](https://docs.ollama.com/capabilities/structured-outputs) and limits generated tokens through [num_predict](https://docs.ollama.com/modelfile). With streaming enabled, it assembles newline-delimited chat messages. It reads prompt and evaluation counts from the completion event. Capsule still validates the resulting proposal before accepting it.

If discovery works but generation fails, confirm the model is local and can handle the schema. For slow model loading, increase `--timeout` during setup. Reduce `--context-limit` for small models. If an older server lacks the required metadata, update it or use another explicitly selected [provider](ai-providers.md).
