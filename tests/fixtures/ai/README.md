# Diagnostic fixtures

These deliberately broken inputs exercise deterministic detection and patch review. Never use them for deployment. Static tests in `crates/capsule-patches/tests` do not run project commands.

| Folder | Intended fault |
| --- | --- |
| unsupported-node | The local version file requires a nonexistent major version while the application accepts Node.js 22 |
| incorrect-script | The start override names a missing script |
| incorrect-port | The server binds to 9011 through a variable while detection selects the default 3000 |
| missing-env | Startup requires an unset message |
| postgres-localhost | A container tries to find a managed PostgreSQL server on its own loopback |
| missing-python-dependency | The Flask entry point imports an undeclared package |
| docker-workdir | The server is copied to /app before switching to an unrelated directory |
| invalid-package | A trailing comma invalidates the package manifest |
