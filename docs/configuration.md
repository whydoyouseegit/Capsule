# Project configuration

Use `cap init` for a version 1 starter and `cap inspect . --verbose` to check a file. The [JSON Schema](capsule.schema.json) covers both versions. CLI values take precedence over project configuration, then detection and defaults. Safety rules remain enforced. Unknown fields, invalid types, unsupported versions and incompatible service bindings fail validation.

```yaml
version: 2
name: preview
runtime:
  language: node
  version: "24"
  packageManager: npm
build:
  install: npm ci
  command: npm run build
start:
  command: npm run start
  port: 3000
services:
  postgres:
    version: "17"
    database: preview
    persistent: true
  redis:
    version: "7"
    persistent: false
environment:
  DATABASE_URL:
    from: services.postgres.url
  DATABASE_DIRECT_URL:
    from: services.postgres.url
  REDIS_URL:
    from: services.redis.url
  SESSION_SECRET:
    generate: true
    secret: true
resources:
  memory: 2G
  cpu: 2
healthcheck:
  path: /
  timeout: 60
```

Quote runtime and service versions. Use a database identifier starting with a letter, followed by letters, digits or underscores. Cache services use index zero. References use services.PROVIDER.FIELD. Allowed fields are url, host, user, database, password and port. The provider must be declared. A referenced value cannot also be generated or have a default. Never put credentials in configuration.

A health check accepts a local absolute path and a timeout from 1 to 300 seconds. Configured probes require a successful HTTP response. The legacy default accepts any non-server-error HTTP response on /. See [migrations](migrations.md) for custom commands and [services](services.md) for version choices.
