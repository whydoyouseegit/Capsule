# Environment management

Inspect variables with `cap inspect . --output detailed`. Capsule reads templates, supported code references, Compose, Dockerfile ENV and capsule.yaml without executing project code. Source scope is a heuristic. Check dynamic lookups and application defaults manually.

Each variable has independent attributes.

| Field | Values |
| --- | --- |
| requirement | Required, Optional, Unknown |
| sensitivity | Secret, Public |
| state | Missing, Managed, Generated, Provided |
| scope | Runtime, Build, Test, Development |

The legacy classification field remains in JSON. Use the independent fields for new clients. DATABASE_URL, DATABASE_DIRECT_URL, DIRECT_URL, cache URLs, MongoDB URIs and key, password, token and secret names receive secret treatment. Required and Secret can both apply.

```sh
cap run . --add-env --db postgres
cap run . --no-services --env-file ./local.env
cap env list demo
cap env sources demo
cap env validate demo
cap env generate demo SESSION_SECRET
cap env generate demo ENCRYPTION_KEY --hex-bytes 32
cap env edit demo
```

Use arrows to navigate, Enter to edit, G to generate, D to clear and Escape to cancel. Choose Save and continue after supplying required keys. Managed bindings are protected. Adding a key prompts for hidden input. Imports use single-line KEY=value entries, without shell evaluation, expansion or duplicate keys.

Known, required local signing and session secrets use 32 random bytes encoded as hexadecimal. For encryption keys explicitly select 16, 24 or 32 bytes when the consumer expects hex. Provide a value manually for a different encoding. External tokens, provider keys, SMTP passwords and OAuth credentials must come from the user. Confirm before rotating an existing generated key. Rotation can invalidate sessions or make encrypted content unreadable.

Service mappings supply detected DIRECT_URL and DATABASE_DIRECT_URL alongside DATABASE_URL. They also support host, port, user, database and password fields. Use explicit bindings for custom names. Browser and build variables are identified for review. Runtime secrets are never build arguments. Applications that need a live database or secrets during compilation need a different build design.

Values live in the OS vault by operation ID. SQLite holds metadata. Use --temporary-env to avoid persistent vault entries. Docker stores the runtime environment until the container is removed. Temporary mode can leave a retained volume without recoverable credentials. Use backups. Avoid sending secret-bearing logs or Docker inspect output to support channels.
