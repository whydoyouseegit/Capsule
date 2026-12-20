# Capsule 0.2.0 validation

## Test environment

The Windows x86-64 client ran against a disposable Alpine Linux guest with Docker Engine 28.3.3, CPU emulation, a private named pipe and loopback forwarding. The existing Docker Desktop context did not respond. No Docker Desktop, WSL, BIOS, shell profile or global Git settings were changed. The VM, forwarding and isolated application data were test infrastructure. A normal installation requires a local Docker Engine.

## Windows workspace and installation

```sh
cargo fmt --all
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release
cargo install --locked --offline --path crates/capsule-cli --root ./target/install --target-dir target
```

All commands passed using the local dependency cache and an isolated installation root. Both installed binaries returned version 0.2.0. The final Windows release executables each occupied 12,232,192 bytes. The workspace passed 41 tests with 9 Docker tests ignored by default on Windows.

## Live checks during development

Six Docker cases passed in separate serial runs with explicit selection. These runs preceded the last UI and cache refinements.

- `lifecycle_and_cleanup` exercised HTTP readiness and lifecycle operations for static HTML, Dockerfile and restricted Compose projects.
- `failed_build_removes_only_new_resources` checked ownership during cleanup.
- `launch_refuses_missing_values_and_busy_port` checked launch preconditions.
- `failed_migration_preserves_data_and_removes_containers` checked failure handling.
- `concurrent_creation_and_offline_image_reuse` checked contention and a real offline launch.
- `service_edits_keep_the_existing_network_and_require_purge_consent` checked service operations and refusal to purge without separate consent.

Additional tests used small local HTTP applications with database clients. PostgreSQL 17 and MySQL 8.4 each accepted writes with an application user. After an instance restart the inserted data and Redis 7 key were still present. Unauthenticated Redis access failed. A PostgreSQL migration checked that the application role lacked superuser, database creation and role creation privileges. The job received no Redis credentials. A PostgreSQL and Valkey 8 application also completed a write and an authenticated cache operation. A MariaDB 11.4 and Redis 7 app returned a row count of one, a cache counter of one and a successful ping. Confirming --purge-data on this disposable instance removed exactly the two named test volumes. All other volume IDs remained unchanged.

A spot check of 22 live containers (six apps, ten services and six relays) found resource limits, dropped capabilities, no-new-privileges and no published service ports. A search for sixteen distinct generated test values across 247 artifacts found no matches. The sample covered the latest 500 log lines per container, app image metadata and history, SQLite files and repository cache files. It cannot rule out every encoding or leak in arbitrary application code.

An isolated 0.1.0 instance appeared as running in 0.2.0 and returned HTTP 200 after restart. A separate Windows Credential Manager test verified generated session and encryption values after container replacement. In a Windows pseudoterminal the attached L and S keys displayed logs and live statistics, R restarted the application with HTTP 200 and Q exited with code 0.

During HTTP readiness, Ctrl+C in a Windows pseudoterminal returned E_INTERRUPTED with process exit 130. The before and after inventories of 40 labeled Docker resources matched. A separate forced termination of the wrapper and its child left a partial deployment marked FAILED. Removing that test instance restored the same inventory.

## Public repository check

The reviewed [WEBGUARD revision](https://github.com/whydoyouseegit/WEBGUARD/tree/148b17f23225b58983bb87370ed84c94b98ec0ac) used Next.js, npm, Node.js 24 and PostgreSQL. Inspection of the working tree found eleven variables including three required secrets, DATABASE_URL, DATABASE_DIRECT_URL and SESSION_SECRET. A regression test covers the loss of optional status after stripping template values for cache storage.

| Operation | Elapsed time in one successful series |
| --- | ---: |
| `cap inspect github.com/whydoyouseegit/WEBGUARD` with an empty Capsule cache | 10.263 s |
| Repeat inspection online | 0.895 s |
| `cap run github.com/whydoyouseegit/WEBGUARD --dry-run` | 0.898 s |
| Repeat inspection with --offline | 0.162 s |

These release-build observations are a single development run. Network conditions varied considerably. Later cold retries encountered Git transport failures and a 240 s timeout. The final executable also read the earlier cached revision offline and completed a dry run pinned to that SHA. An offline miss failed closed. Incremental reuse across two different public commits was not measured.

The real application ran with a fresh private PostgreSQL 17 instance, temporary runtime credentials, loopback APP_ORIGIN and WORKER_MODE=external. No external worker, site scan or production database was used. The separately authorized Drizzle job finished as Applied. The home page returned HTTP 200 with 52,658 bytes. A database query as capsule_app counted ten tables in the public schema. Launch took 835.608 s under emulation, including a 769.24 s application build. The temporary endpoint was for validation only.

## Coverage limits

The complete framework readiness, managed application matrix and extended service matrix were not run as Rust integration cases. The Unix SIGINT case does not compile into the Windows suite. Linux CI is configured to exercise these cases with Docker on push. Native Linux and macOS builds, hosted CI and a live MongoDB deployment remain unverified. A passing subset does not establish support for all versions, dependency combinations or host configurations.
